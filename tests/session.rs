mod common;

use common::{field, fixture, hex};
use wowchat::game::chat::{self, NameQueue, tp};
use wowchat::game::opcodes::wotlk::{SMSG_GM_MESSAGECHAT, SMSG_MESSAGECHAT};
use wowchat::game::warden::{MopWarden, Warden, WardenHandler as _};

const SELF: u64 = 0x99;

fn chat_body(tp: u8, lang: i32, guid: u64, channel: Option<&str>, text: &str) -> Vec<u8> {
    let mut b = vec![tp];
    b.extend_from_slice(&lang.to_le_bytes());
    b.extend_from_slice(&guid.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    if let Some(c) = channel {
        b.extend_from_slice(c.as_bytes());
        b.push(0);
    }
    b.extend_from_slice(&guid.to_le_bytes());
    b.extend_from_slice(&i32::try_from(text.len() + 1).unwrap_or(i32::MAX).to_le_bytes());
    b.extend_from_slice(text.as_bytes());
    b.extend_from_slice(&[0, 0]);
    b
}

fn all(_: u8, _: Option<&str>) -> bool {
    true
}

#[test]
fn parses_guild_chat_wotlk() {
    let body = chat_body(tp::GUILD, 7, 0x42, None, "hello guild");
    let m = chat::parse_chat_wotlk(SMSG_MESSAGECHAT, &body, SELF, &all).unwrap();
    assert_eq!(
        (m.tp, m.sender_guid, m.text.as_str(), m.channel),
        (tp::GUILD, 0x42, "hello guild", None)
    );
    assert_eq!(m.sender, None);
}

#[test]
fn parses_custom_channel_and_filters_unwanted() {
    let body = chat_body(tp::CHANNEL, 7, 0x42, Some("WorldChat"), "hi");
    let wants = |t: u8, c: Option<&str>| t == tp::CHANNEL && c == Some("worldchat");
    let m = chat::parse_chat_wotlk(SMSG_MESSAGECHAT, &body, SELF, &wants).unwrap();
    assert_eq!(m.channel.as_deref(), Some("WorldChat"));
    let other = chat_body(tp::CHANNEL, 7, 0x42, Some("Trade"), "wts");
    assert!(chat::parse_chat_wotlk(SMSG_MESSAGECHAT, &other, SELF, &wants).is_none());
}

#[test]
fn gm_chat_skips_the_gm_name() {
    let normal = chat_body(tp::GUILD, 7, 0x42, None, "gm says");
    let mut body = normal[..17].to_vec();
    body.extend_from_slice(&5u32.to_le_bytes());
    body.extend_from_slice(b"GmBob\0");
    body.extend_from_slice(&normal[17..]);
    let m = chat::parse_chat_wotlk(SMSG_GM_MESSAGECHAT, &body, SELF, &all).unwrap();
    assert_eq!(m.text, "gm says");
}

#[test]
fn skips_addon_and_own_messages() {
    assert!(
        chat::parse_chat_wotlk(
            SMSG_MESSAGECHAT,
            &chat_body(tp::GUILD, -1, 0x42, None, "x"),
            SELF,
            &all
        )
        .is_none()
    );
    assert!(
        chat::parse_chat_wotlk(
            SMSG_MESSAGECHAT,
            &chat_body(tp::GUILD, 7, SELF, None, "x"),
            SELF,
            &all
        )
        .is_none()
    );
    let system = chat_body(tp::SYSTEM, 0, SELF, None, "server says");
    assert!(chat::parse_chat_wotlk(SMSG_MESSAGECHAT, &system, SELF, &all).is_some());
}

#[test]
fn truncated_chat_is_ignored() {
    let body = chat_body(tp::GUILD, 7, 0x42, None, "hello");
    assert!(chat::parse_chat_wotlk(SMSG_MESSAGECHAT, &body[..20], SELF, &all).is_none());
}

#[test]
fn builds_chat_packet() {
    let p = chat::build_chat(tp::WHISPER, 7, "yo", Some("Bob"));
    assert_eq!(hex(&p), "0700000007000000426f6200796f00");
}

#[test]
fn parses_packed_guid_name_query() {
    let body = [0b0000_0101, 0x42, 0x01, 0, b'B', b'o', b'b', 0, 0, 1, 0, 8];
    assert_eq!(
        chat::parse_name_query_wotlk(&body),
        Some((0x01_0042, "Bob".to_owned(), 8))
    );
}

#[test]
fn name_query_queue_preserves_order() {
    let mut q = NameQueue::default();
    let m = |text: &str| {
        chat::parse_chat_wotlk(
            SMSG_MESSAGECHAT,
            &chat_body(tp::GUILD, 7, 0x42, None, text),
            SELF,
            &all,
        )
        .unwrap()
    };
    assert!(q.push(m("one")), "first message for a guid asks for the name");
    assert!(!q.push(m("two")), "second waits for the same answer");
    let out = q.resolve(0x42, "Bob", 8);
    assert_eq!(
        out.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        ["one", "two"]
    );
    assert!(out.iter().all(|m| m.sender.as_deref() == Some("Bob")));
    assert!(
        out.iter().all(|m| m.sender_class == Some(8)),
        "name query fills the class"
    );
    assert_eq!(q.resolve(0x42, "Bob", 8), Vec::new());
}

#[test]
fn warden_mop_responses_match_scala() {
    for session in fixture("warden_mop").as_array().unwrap() {
        let mut warden = MopWarden::new(&field(session, "session_key"));
        for step in session["steps"].as_array().unwrap() {
            let (id, reply) = warden.handle(&field(step, "encrypted"));
            assert_eq!(u64::from(id), step["id"].as_u64().unwrap());
            assert_eq!(
                reply.map(|r| hex(&r)),
                step["reply"].as_str().map(str::to_owned),
                "step {id}"
            );
        }
    }
}

#[test]
fn warden_responses_match_scala() {
    for session in fixture("warden").as_array().unwrap() {
        let mut warden = Warden::new(&field(session, "session_key"));
        for step in session["steps"].as_array().unwrap() {
            let (id, reply) = warden.handle(&field(step, "encrypted"));
            assert_eq!(u64::from(id), step["id"].as_u64().unwrap());
            assert_eq!(
                reply.map(|r| hex(&r)),
                step["reply"].as_str().map(str::to_owned),
                "step {id}"
            );
        }
    }
}

#[test]
fn server_message_texts_match_scala() {
    let body = |t: u32, text: &str| {
        let mut b = t.to_le_bytes().to_vec();
        b.extend_from_slice(text.as_bytes());
        b.push(0);
        b
    };
    assert_eq!(
        chat::parse_server_message(&body(1, "5:00")).as_deref(),
        Some("Shutdown in 5:00")
    );
    assert_eq!(
        chat::parse_server_message(&body(2, "1:00")).as_deref(),
        Some("Restart in 1:00")
    );
    assert_eq!(
        chat::parse_server_message(&body(4, "")).as_deref(),
        Some("Shutdown cancelled.")
    );
    assert_eq!(
        chat::parse_server_message(&body(5, "")).as_deref(),
        Some("Restart cancelled.")
    );
    assert_eq!(
        chat::parse_server_message(&body(3, "Hello")).as_deref(),
        Some("Hello")
    );
    assert_eq!(chat::parse_server_message(&[1, 0]), None);
}

#[test]
fn chat_type_bytes() {
    use wowchat::config::ChatType;
    assert_eq!(chat::tp_for(ChatType::Guild), tp::GUILD);
    assert_eq!(chat::tp_for(ChatType::Officer), tp::OFFICER);
    assert_eq!(chat::tp_for(ChatType::System), tp::SYSTEM);
    assert_eq!(chat::tp_for(ChatType::Channel), tp::CHANNEL);
}
