mod common;

use common::{field, fixture, hex};
use wowchat::config::Expansion;
use wowchat::game::chat::tp;
use wowchat::game::opcodes::Op;
use wowchat::game::proto::{AuthInput, Character, ParsedChat, for_expansion};

#[test]
fn auth_session_through_the_trait() {
    let p = for_expansion(Expansion::Wotlk);
    for v in fixture("auth_session").as_array().into_iter().flatten() {
        let key: [u8; 40] = field(v, "session_key").try_into().unwrap_or([0; 40]);
        let seed = u32::try_from(v["server_seed"].as_u64().unwrap_or(0)).unwrap_or(0);
        let mut challenge = vec![1, 0, 0, 0];
        challenge.extend_from_slice(&seed.to_be_bytes());
        challenge.extend_from_slice(&[0; 32]);
        let body = p.auth_session(&AuthInput {
            account: v["account"].as_str().unwrap_or("").as_bytes(),
            build: u16::try_from(v["build"].as_u64().unwrap_or(0)).unwrap_or(0),
            realm_id: u32::try_from(v["realm_id"].as_u64().unwrap_or(0)).unwrap_or(0),
            challenge: &challenge,
            client_seed: u32::try_from(v["client_seed"].as_u64().unwrap_or(0)).unwrap_or(0),
            session_key: &key,
        });
        assert_eq!(body.as_deref().map(hex), v["payload"].as_str().map(str::to_owned));
    }
    assert_eq!(
        p.auth_session(&AuthInput {
            account: b"A",
            build: 12340,
            realm_id: 1,
            challenge: &[1, 0, 0],
            client_seed: 0,
            session_key: &[0; 40],
        }),
        None,
        "short challenge"
    );
}

#[test]
fn chat_send_through_the_trait() {
    let p = for_expansion(Expansion::Wotlk);
    let (opcode, body) = p.build_chat(tp::GUILD, 7, "hi", None).unwrap_or_default();
    assert_eq!(opcode, 0x95);
    assert_eq!(
        body.as_ref(),
        wowchat::game::chat::build_chat(tp::GUILD, 7, "hi", None).as_ref()
    );
}

#[test]
fn guild_achievement_is_its_own_result() {
    let p = for_expansion(Expansion::Wotlk);
    let mut b = vec![tp::GUILD_ACHIEVEMENT, 0, 0, 0, 0];
    b.extend_from_slice(&0x42u64.to_le_bytes());
    b.extend_from_slice(&[0; 12]);
    b.extend_from_slice(&1u32.to_le_bytes());
    b.push(0);
    b.push(0);
    b.extend_from_slice(&6u32.to_le_bytes());
    let all = |_: u8, _: Option<&str>| true;
    assert_eq!(
        p.parse_chat(Op::SmsgMessagechat, &b, 0x99, &all),
        Some(ParsedChat::Achievement { guid: 0x42, id: 6 })
    );
}

#[test]
fn character_and_login() {
    let p = for_expansion(Expansion::Wotlk);
    let mut b = vec![1];
    b.extend_from_slice(&0x1234u64.to_le_bytes());
    b.extend_from_slice(b"Faust\0");
    b.push(2);
    b.extend_from_slice(&[0; 8 + 4 + 4 + 12]);
    b.extend_from_slice(&77u32.to_le_bytes());
    assert_eq!(
        p.find_character(&b, "faust"),
        Some(Character {
            guid: 0x1234,
            name: "Faust".into(),
            race: 2,
            guild_guid: 77
        })
    );
    assert_eq!(p.player_login(0x1234).as_ref(), 0x1234u64.to_le_bytes());
    assert_eq!(p.guild_query(77, 0x1234).as_ref(), 77u32.to_le_bytes());
    assert_eq!(p.join_channel(5, "x").as_ref(), [5, 0, 0, 0, 0, 1, b'x', 0, 0]);
    assert!(p.time_sync());
}

#[test]
fn queue_position_matches_scala() {
    let p = for_expansion(Expansion::Wotlk);
    let mut long = vec![0x1B];
    long.extend_from_slice(&[0; 10]);
    long.extend_from_slice(&9u32.to_le_bytes());
    assert_eq!(
        p.auth_result(&long),
        (Some(0x1B), Some(9)),
        "14 bytes after the code: skip 10"
    );
    let mut short = vec![0x1B];
    short.extend_from_slice(&5u32.to_le_bytes());
    short.extend_from_slice(&[0; 9]);
    assert_eq!(
        p.auth_result(&short),
        (Some(0x1B), Some(5)),
        "13 bytes after the code: no skip"
    );
}
