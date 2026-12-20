use std::time::{Duration, Instant};

use serde_json::Value;
use wowchat::bridge::who::{self, Lookup, Pending, Reply};
use wowchat::config::Expansion;
use wowchat::game::guild::{self, GuildMember, GuildSnapshot, WhoEntry};

fn cstr(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

#[test]
fn who_request_layout() {
    let mut want = Vec::new();
    want.extend_from_slice(&0u32.to_le_bytes());
    want.extend_from_slice(&100u32.to_le_bytes());
    want.extend_from_slice(b"Faust\0\0");
    want.extend_from_slice(&u32::MAX.to_le_bytes());
    want.extend_from_slice(&u32::MAX.to_le_bytes());
    want.extend_from_slice(&0u32.to_le_bytes());
    want.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(guild::build_who("Faust").as_ref(), want.as_slice());
}

fn entry(b: &mut Vec<u8>, name: &str, guild: &str, level: u32, class: u32, race: u32, zone: u32) {
    cstr(b, name);
    cstr(b, guild);
    for v in [level, class, race] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.push(1);
    b.extend_from_slice(&zone.to_le_bytes());
}

#[test]
fn who_response_parse() {
    let mut b = 2u32.to_le_bytes().to_vec();
    b.extend_from_slice(&2u32.to_le_bytes());
    entry(&mut b, "Faust", "Forge", 80, 3, 10, 1);
    entry(&mut b, "Faustina", "", 12, 8, 1, 2);
    let r = guild::parse_who_wotlk(&b).unwrap();
    assert_eq!(r.len(), 2);
    assert_eq!(
        r[0],
        WhoEntry {
            name: "Faust".into(),
            guild: "Forge".into(),
            level: 80,
            class: 3,
            race: 10,
            zone: 1
        }
    );
    assert_eq!(guild::parse_who_wotlk(&[0; 8]), Some(Vec::new()));
}

fn lookup() -> Lookup {
    Lookup {
        expansion: Expansion::Wotlk,
        coa: true,
        icon_base: None,
    }
}

fn member(name: &str, online: bool) -> GuildMember {
    GuildMember {
        name: name.into(),
        online,
        class: 8,
        level: 70,
        zone: 1,
        last_logoff_days: 1.0,
        public_note: String::new(),
        officer_note: String::new(),
    }
}

fn roster(members: &[(&str, bool)]) -> GuildSnapshot {
    let mut s = GuildSnapshot {
        name: "Forge".into(),
        ..GuildSnapshot::default()
    };
    for (i, (n, o)) in members.iter().enumerate() {
        s.members.insert(i as u64, member(n, *o));
    }
    s
}

fn online(name: &str) -> WhoEntry {
    WhoEntry {
        name: name.into(),
        guild: String::new(),
        level: 80,
        class: 3,
        race: 1,
        zone: 1,
    }
}

fn footers(cards: &[wowchat::discord::cards::Card]) -> Vec<String> {
    cards
        .iter()
        .map(|c| {
            let v = serde_json::to_value(c).unwrap_or_default();
            let parts = v["components"].as_array().cloned().unwrap_or_default();
            parts
                .iter()
                .rev()
                .find_map(|p| p.get("content").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_default()
        })
        .collect()
}

#[test]
fn exact_online_match_wins() {
    let cards = who::answer(
        "faust",
        &[online("Faustina"), online("Faust")],
        &roster(&[("Faust", false)]),
        &lookup(),
    );
    assert_eq!(footers(&cards), ["-# 🟢 Online"]);
}

#[test]
fn roster_exact_then_contains() {
    let r = roster(&[("Faust", false), ("Faustus", false), ("Bob", false)]);
    assert_eq!(
        footers(&who::answer("FAUST", &[], &r, &lookup())),
        ["-# ⚫ Offline"]
    );
    let many = roster(&[
        ("Aaron", false),
        ("Baron", false),
        ("Caron", false),
        ("Daron", false),
    ]);
    assert_eq!(who::answer("aron", &[], &many, &lookup()).len(), 3);
    let none = who::answer("zed", &[], &many, &lookup());
    assert_eq!(footers(&none), ["No player named **zed** is currently playing."]);
}

#[test]
fn online_roster_member_gets_online_card() {
    let cards = who::answer("Faust", &[], &roster(&[("Faust", true)]), &lookup());
    assert_eq!(footers(&cards), ["-# 🟢 Online"]);
}

#[test]
fn approximate_results_cap_at_three() {
    let results: Vec<WhoEntry> = ["Fa1", "Fa2", "Fa3", "Fa4"].iter().map(|n| online(n)).collect();
    assert_eq!(who::answer("fa", &results, &roster(&[]), &lookup()).len(), 3);
}

fn reply(n: u64) -> Reply {
    Reply {
        app_id: 1,
        token: format!("t{n}"),
    }
}

#[test]
fn pending_is_fifo_capped_and_times_out() {
    let t = Instant::now();
    let mut p = Pending::default();
    let evicted: Vec<String> = (0..6)
        .filter_map(|i| p.push(reply(i), format!("n{i}"), t))
        .map(|(r, _)| r.token)
        .collect();
    assert_eq!(evicted, ["t0"], "the evicted request still gets an answer");
    assert_eq!(
        p.pop().map(|(r, n)| (r.token, n)),
        Some(("t1".into(), "n1".into())),
        "the oldest of six is dropped"
    );
    assert_eq!(p.expired(t + Duration::from_secs(9)).len(), 0);
    assert_eq!(p.expired(t + Duration::from_secs(10)).len(), 4);
    assert!(p.pop().is_none());
}
