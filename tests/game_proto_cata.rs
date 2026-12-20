mod common;

use bytes::{BufMut as _, BytesMut};
use common::proto_kat::{auth_sessions, builds, cut_bodies_never_mislead, parse_body, parses};
use flate2::{Compress, Compression, FlushCompress};
use tokio_util::codec::{Decoder as _, Encoder as _};
use wowchat::config::Expansion::Cataclysm;
use wowchat::game::Packet;
use wowchat::game::chat::tp;
use wowchat::game::guild::GuildSnapshot;
use wowchat::game::proto::for_expansion;

fn no_snapshot(_: &serde_json::Value) -> GuildSnapshot {
    GuildSnapshot::default()
}

#[test]
fn auth_session_cata() {
    auth_sessions(Cataclysm, "auth_session_cata");
}

#[test]
fn packets_cata() {
    assert_eq!(builds(Cataclysm, "packets_cata"), 18);
    assert_eq!(parses(Cataclysm, "packets_cata", &no_snapshot), 26);
}

/// What a Cataclysm server sends before the crypt is set up: plain header, id with 0x8000.
#[allow(clippy::unwrap_used)]
fn compressed_frame(z: &mut Compress, id: u16, body: &[u8]) -> Vec<u8> {
    let mut deflated = Vec::with_capacity(body.len() + 64);
    z.compress_vec(body, &mut deflated, FlushCompress::Sync).unwrap();
    let mut payload = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    payload.extend_from_slice(&deflated);
    let mut out = u16::try_from(payload.len() + 2).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(&(id | 0x8000).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

#[test]
fn cata_inflater_keeps_context() {
    let mut z = Compress::new(Compression::default(), true);
    let first = b"Raid on Sunday! Raid on Sunday! Raid on Sunday!".to_vec();
    let second = b"Raid on Sunday! again, from the shared window".to_vec();
    let mut wire = BytesMut::new();
    wire.extend_from_slice(&compressed_frame(&mut z, 0x0705, &first));
    wire.extend_from_slice(&compressed_frame(&mut z, 0x0705, &second));
    let mut codec = for_expansion(Cataclysm).codec();
    let a = codec.decode(&mut wire).unwrap().unwrap();
    let b = codec.decode(&mut wire).unwrap().unwrap();
    assert_eq!((a.id, a.body.as_ref()), (0x0705, first.as_slice()));
    assert_eq!((b.id, b.body.as_ref()), (0x0705, second.as_slice()));
    assert_eq!(wire.len(), 0);
}

#[test]
fn corrupt_compressed_packet_is_an_error() {
    let mut wire = BytesMut::new();
    wire.put_u16(8);
    wire.put_u16_le(0x8705);
    wire.put_u32_le(10);
    wire.put_slice(&[1, 2]);
    assert!(for_expansion(Cataclysm).codec().decode(&mut wire).is_err());
}

#[test]
fn truncated_bitpacked_is_none() {
    assert!(cut_bodies_never_mislead(Cataclysm, "packets_cata", &["auth_response", "motd"]) > 1000);
    let roster = parse_body("packets_cata", "guild_roster", "online_and_offline");
    let p = for_expansion(Cataclysm);
    for n in 0..roster.len() {
        assert_eq!(p.parse_roster(&roster[..n]), None, "cut at {n}");
    }
}

#[test]
fn unsupported_send_type_is_none() {
    let p = for_expansion(Cataclysm);
    for t in [
        tp::SYSTEM,
        0x02,
        tp::TEXT_EMOTE,
        tp::ACHIEVEMENT,
        tp::GUILD_ACHIEVEMENT,
    ] {
        assert_eq!(p.build_chat(t, 7, "hi", None), None, "type {t:#04x}");
    }
    assert!(p.build_chat(tp::GUILD, 7, "hi", None).is_some());
}

#[test]
fn wow_connection_reply_is_plain() {
    let p = for_expansion(Cataclysm);
    let body = p.wow_connection().unwrap();
    assert_eq!(body.as_ref(), b"RLD OF WARCRAFT CONNECTION - CLIENT TO SERVER\0");
    let mut codec = p.codec().with_expansion(Cataclysm);
    codec.init_crypt(&[7; 40]);
    let mut out = BytesMut::new();
    codec
        .encode(
            Packet {
                id: 0x4F57,
                body: body.clone(),
            },
            &mut out,
        )
        .unwrap();
    let mut want = u16::try_from(body.len() + 2).unwrap().to_be_bytes().to_vec();
    want.extend_from_slice(&[0x57, 0x4F]);
    want.extend_from_slice(&body);
    assert_eq!(out.as_ref(), want.as_slice());
    assert_eq!(
        for_expansion(wowchat::config::Expansion::Wotlk).wow_connection(),
        None
    );
}
