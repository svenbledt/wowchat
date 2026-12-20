mod common;

use common::proto_kat::{auth_sessions, builds, parse_body, parses};
use wowchat::config::Expansion::{Tbc, Vanilla};
use wowchat::game::guild::GuildSnapshot;
use wowchat::game::proto::for_expansion;

fn no_snapshot(_: &serde_json::Value) -> GuildSnapshot {
    GuildSnapshot::default()
}

#[test]
fn auth_session_vanilla() {
    auth_sessions(Vanilla, "auth_session_vanilla");
}

#[test]
fn auth_session_tbc() {
    auth_sessions(Tbc, "auth_session_tbc");
}

#[test]
fn packets_vanilla() {
    assert_eq!(builds(Vanilla, "packets_vanilla"), 17);
    assert_eq!(parses(Vanilla, "packets_vanilla", &no_snapshot), 21);
}

#[test]
fn packets_tbc() {
    assert_eq!(builds(Tbc, "packets_tbc"), 17);
    assert_eq!(parses(Tbc, "packets_tbc", &no_snapshot), 23);
}

#[test]
fn vanilla_who_has_no_gender() {
    let body = parse_body("packets_vanilla", "who", "two");
    let entries = for_expansion(Vanilla).parse_who(&body).unwrap_or_default();
    assert_eq!(entries.iter().map(|e| e.zone).collect::<Vec<_>>(), [1519, 99999]);
    assert_ne!(
        for_expansion(Tbc).parse_who(&body),
        Some(entries),
        "TBC reads a gender byte"
    );
}

#[test]
fn vanilla_roster_layout() {
    let body = parse_body("packets_vanilla", "guild_roster", "online_and_offline");
    assert_eq!(
        for_expansion(Vanilla).parse_roster(&body).map(|(_, m)| m.len()),
        Some(2)
    );
    assert_eq!(
        for_expansion(Tbc).parse_roster(&body),
        None,
        "TBC ranks are 56 bytes, not 4"
    );
}

#[test]
fn keep_alive_and_time_sync() {
    assert!(!for_expansion(Vanilla).keep_alive());
    assert!(!for_expansion(Vanilla).time_sync());
    assert!(for_expansion(Tbc).keep_alive());
    assert!(for_expansion(Tbc).time_sync());
}
