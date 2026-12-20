mod common;

use bytes::BytesMut;
use common::proto_kat::{auth_sessions, builds, cut_bodies_never_mislead, parse_body, parses};
use flate2::{Compress, Compression, FlushCompress};
use serde_json::Value;
use tokio_util::codec::{Decoder as _, Encoder as _};
use wowchat::config::Expansion::Mop;
use wowchat::crypto::header::{HeaderCrypt, MopCrypt};
use wowchat::game::Packet;
use wowchat::game::guild::{GuildMember, GuildSnapshot};
use wowchat::game::proto::{for_expansion, mop};

const KEY: [u8; 40] = [9; 40];

fn snapshot(input: &Value) -> GuildSnapshot {
    let mut s = GuildSnapshot::default();
    let Some(snap) = input.get("snapshot") else {
        return s;
    };
    for m in snap["members"].as_array().into_iter().flatten() {
        s.members.insert(
            m["guid"].as_u64().unwrap_or(0),
            GuildMember {
                name: m["name"].as_str().unwrap_or_default().to_owned(),
                online: true,
                class: 1,
                level: 1,
                zone: 0,
                last_logoff_days: 0.0,
                public_note: String::new(),
                officer_note: String::new(),
            },
        );
    }
    for (k, r) in snap["ranks"].as_object().into_iter().flatten() {
        s.ranks
            .insert(k.parse().unwrap_or(0), r.as_str().unwrap_or_default().to_owned());
    }
    s
}

#[test]
fn auth_session_mop() {
    auth_sessions(Mop, "auth_session_mop");
}

#[test]
fn packets_mop() {
    assert_eq!(builds(Mop, "packets_mop"), 18);
    assert_eq!(parses(Mop, "packets_mop", &snapshot), 36);
}

fn ranks_case(case: &str) -> (Vec<u8>, GuildSnapshot) {
    let d = common::fixture("packets_mop");
    let v = d["parse"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["name"] == "guild_ranks_update" && v["case"] == case)
        .cloned()
        .unwrap_or_default();
    (
        parse_body("packets_mop", "guild_ranks_update", case),
        snapshot(&v["input"]),
    )
}

#[test]
fn mop_rank_update_unknown_guid() {
    let (body, roster) = ranks_case("guid_not_in_roster");
    assert_eq!(
        mop::rank_change(&body, &roster),
        Some(Err(
            "GUID 3735879681 for SMSG_GUILD_RANKS_UPDATE not found in guild roster!".to_owned()
        ))
    );
    let (body, roster) = ranks_case("target_not_in_roster");
    assert_eq!(
        mop::rank_change(&body, &roster),
        Some(Err(
            "Target GUID 3735879681 for SMSG_GUILD_RANKS_UPDATE not found in guild roster!".to_owned()
        ))
    );
    let (body, roster) = ranks_case("rank_not_found");
    assert_eq!(
        mop::rank_change(&body, &roster),
        Some(Err("Rank ID 9 for SMSG_GUILD_RANKS_UPDATE not found!".to_owned()))
    );
    let (body, roster) = ranks_case("guid_not_in_roster");
    let p = for_expansion(Mop);
    let op = wowchat::game::opcodes::Op::SmsgGuildRanksUpdate;
    assert_eq!(p.parse_guild_event(op, &body, &roster), None);
}

#[test]
fn truncated_bitpacked_is_none() {
    assert!(cut_bodies_never_mislead(Mop, "packets_mop", &["auth_response", "motd"]) > 1000);
    let roster = parse_body("packets_mop", "guild_roster", "online_and_offline");
    let p = for_expansion(Mop);
    for n in 0..roster.len() {
        assert_eq!(p.parse_roster(&roster[..n]), None, "cut at {n}");
    }
}

fn mop_codec() -> wowchat::game::GameCodec {
    let mut c = for_expansion(Mop).codec();
    c.init_crypt(&KEY);
    c
}

#[test]
fn mop_frame_round_trip() {
    let body = b"hello mop".to_vec();
    let mut out = BytesMut::new();
    mop_codec()
        .encode(
            Packet {
                id: 0x0CAE,
                body: body.clone().into(),
            },
            &mut out,
        )
        .unwrap_or_default();
    let mut client = MopCrypt::default();
    client.init(&KEY);
    let mut header = ((9u32 << 13) | 0x0CAE).to_le_bytes();
    client.encrypt(&mut header);
    let mut want = header.to_vec();
    want.extend_from_slice(&body);
    assert_eq!(
        out.as_ref(),
        want.as_slice(),
        "client header: u32 LE size << 13 | id"
    );

    let mut server = MopCrypt::default();
    server.init(&KEY);
    let mut wire = BytesMut::new();
    for (id, b) in [(0x1568u16 ^ 1, &b"first"[..]), (0x0705, &b"second packet"[..])] {
        let mut h = ((u32::try_from(b.len()).unwrap_or(0) << 13) | u32::from(id)).to_le_bytes();
        server.decrypt(&mut h);
        wire.extend_from_slice(&h);
        wire.extend_from_slice(b);
    }
    let mut codec = mop_codec();
    let a = codec.decode(&mut wire).ok().flatten();
    let b = codec.decode(&mut wire).ok().flatten();
    assert_eq!(
        a.map(|p| (p.id, p.body.to_vec())),
        Some((0x1569, b"first".to_vec()))
    );
    assert_eq!(
        b.map(|p| (p.id, p.body.to_vec())),
        Some((0x0705, b"second packet".to_vec()))
    );
}

#[test]
fn mop_plain_header_is_little_endian() {
    let mut wire = BytesMut::from(&[7, 0, 0x49, 0x09, 1, 2, 3, 4, 5][..]);
    let p = for_expansion(Mop).codec().decode(&mut wire).ok().flatten();
    assert_eq!(
        p.map(|p| (p.id, p.body.to_vec())),
        Some((0x0949, vec![1, 2, 3, 4, 5]))
    );
    let mut out = BytesMut::new();
    let mut c = for_expansion(Mop).codec();
    c.encode(
        Packet {
            id: 0x00B2,
            body: vec![9, 9].into(),
        },
        &mut out,
    )
    .unwrap_or_default();
    assert_eq!(out.as_ref(), [4, 0, 0xB2, 0x00, 9, 9]);
}

/// SMSG_COMPRESSED_DATA: `u32 LE size`, 8 checksum bytes, raw deflate of `u16 id, u16 0, body`.
fn compressed(z: &mut Compress, id: u16, body: &[u8]) -> Vec<u8> {
    let mut inner = id.to_le_bytes().to_vec();
    inner.extend_from_slice(&[0, 0]);
    inner.extend_from_slice(body);
    let mut deflated = Vec::with_capacity(inner.len() + 64);
    let _ = z.compress_vec(&inner, &mut deflated, FlushCompress::Sync);
    let mut payload = u32::try_from(inner.len()).unwrap_or(0).to_le_bytes().to_vec();
    payload.extend_from_slice(&[0xAA; 8]);
    payload.extend_from_slice(&deflated);
    let mut out = u16::try_from(payload.len() + 2)
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    out.extend_from_slice(&0x1568u16.to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

#[test]
fn mop_compressed_data_carries_its_id() {
    let mut z = Compress::new(Compression::default(), false);
    let mut wire = BytesMut::new();
    wire.extend_from_slice(&compressed(&mut z, 0x0705, b"guild motd guild motd"));
    wire.extend_from_slice(&compressed(&mut z, 0x0B68, b"guild motd again"));
    let mut codec = for_expansion(Mop).codec();
    let a = codec.decode(&mut wire).ok().flatten();
    let b = codec.decode(&mut wire).ok().flatten();
    assert_eq!(
        a.map(|p| (p.id, p.body.to_vec())),
        Some((0x0705, b"guild motd guild motd".to_vec()))
    );
    assert_eq!(
        b.map(|p| (p.id, p.body.to_vec())),
        Some((0x0B68, b"guild motd again".to_vec()))
    );
}
