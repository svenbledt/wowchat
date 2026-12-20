use wowchat::config::Expansion;
use wowchat::game::{chat, data, guild};

fn cstr(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

#[test]
fn guild_query_reads_name_and_ten_ranks() {
    let mut b = 7u32.to_le_bytes().to_vec();
    cstr(&mut b, "Forge");
    for r in ["GM", "Officer", "", "Member", "Alt", "", "R6", "R7", "R8", "R9"] {
        cstr(&mut b, r);
    }
    let (name, ranks) = guild::parse_guild_query_wotlk(&b).unwrap();
    assert_eq!(name, "Forge");
    assert_eq!(ranks.len(), 8);
    assert_eq!(ranks.get(&1).map(String::as_str), Some("Officer"));
    assert!(!ranks.contains_key(&2));
}

fn member(b: &mut Vec<u8>, guid: u64, online: bool, name: &str, level: u8, class: u8, zone: u32) {
    b.extend_from_slice(&guid.to_le_bytes());
    b.push(u8::from(online));
    cstr(b, name);
    b.extend_from_slice(&3u32.to_le_bytes());
    b.push(level);
    b.push(class);
    b.push(1);
    b.extend_from_slice(&zone.to_le_bytes());
    if !online {
        b.extend_from_slice(&1.5f32.to_le_bytes());
    }
    cstr(b, "public");
    cstr(b, &format!("officer {name}"));
}

#[test]
fn roster_tbc_layout() {
    let mut b = 2u32.to_le_bytes().to_vec();
    cstr(&mut b, "Raid at 8");
    cstr(&mut b, "info");
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&[0u8; 2 * (8 + 48)]);
    member(&mut b, 10, true, "Faust", 80, 3, 4395);
    member(&mut b, 11, false, "Estella", 70, 5, 1);
    let (motd, members) = guild::parse_roster_tbc(&b).unwrap();
    assert_eq!(motd, "Raid at 8");
    assert_eq!(members.len(), 2);
    let faust = &members[&10];
    assert_eq!(
        (
            faust.name.as_str(),
            faust.online,
            faust.level,
            faust.class,
            faust.zone
        ),
        ("Faust", true, 80, 3, 4395)
    );
    let estella = &members[&11];
    assert!(!estella.online);
    assert!((estella.last_logoff_days - 1.5).abs() < f32::EPSILON);
    assert_eq!(estella.public_note, "public");
    assert_eq!(estella.officer_note, "officer Estella");
}

#[test]
fn truncated_roster_is_none() {
    let mut b = 1u32.to_le_bytes().to_vec();
    cstr(&mut b, "m");
    assert!(guild::parse_roster_tbc(&b).is_none());
}

#[test]
fn areas_and_achievements_resolve() {
    assert_eq!(data::area_name(true, Expansion::Wotlk, 1), "Dun Morogh");
    assert_eq!(data::area_name(true, Expansion::Wotlk, 999_999), "Unknown Zone");
    assert_ne!(data::area_name(false, Expansion::Wotlk, 1), "Unknown Zone");
    assert_eq!(data::achievement_name(6), Some("Level 10"));
    assert_eq!(data::achievement_name(0), None);
}

#[test]
fn area_names_keep_their_commas() {
    let with_comma = include_str!("../data/coa_areas.csv").lines().find_map(|l| {
        let (id, name) = l.split_once(',')?;
        name.contains(',')
            .then(|| (id.trim().parse::<u32>().ok(), name.to_owned()))
    });
    if let Some((Some(id), name)) = with_comma {
        assert_eq!(data::area_name(true, Expansion::Wotlk, id), name);
    }
}

#[test]
fn race_and_gender_names() {
    assert_eq!(data::race_name(10), "Blood Elf");
    assert_eq!(data::race_name(0x16), "Worgen");
    assert_eq!(data::race_name(99), "Unknown");
    assert_eq!(data::gender_name(1), "Female");
    assert_eq!(data::gender_name(7), "Unknown");
}

#[test]
fn channel_id_uses_the_first_word() {
    assert_eq!(chat::channel_id("General - Stormwind"), 1);
    assert_eq!(chat::channel_id("trade"), 2);
    assert_eq!(chat::channel_id("MyGuildChannel"), 0);
}

#[test]
fn roster_requests_wait_sixty_seconds() {
    let t = std::time::Instant::now();
    let mut g = guild::GuildState::default();
    assert!(g.request_roster(t), "first request always goes out");
    assert!(!g.request_roster(t + std::time::Duration::from_secs(59)));
    assert!(g.request_roster(t + std::time::Duration::from_secs(60)));
}

#[test]
fn snapshot_carries_query_and_roster() {
    let mut g = guild::GuildState::default();
    g.on_query("Forge".into(), [(0, "GM".to_owned())].into());
    let snap = g.on_roster("motd".into(), std::collections::BTreeMap::new());
    assert_eq!(snap.name, "Forge");
    assert_eq!(snap.motd.as_deref(), Some("motd"));
    assert_eq!(snap.ranks.len(), 1);
}

use guild::{GuildEventKind, GuildMember};

#[test]
fn guild_event_parse() {
    let mut b = vec![0x03, 1];
    cstr(&mut b, "Faust");
    assert_eq!(
        guild::parse_guild_event(&b, false),
        Some((GuildEventKind::Joined, vec!["Faust".to_owned()]))
    );
    assert_eq!(
        guild::parse_guild_event(&[0x0C, 1, b'A', 0], false).map(|e| e.0),
        Some(GuildEventKind::Online)
    );
    assert_eq!(
        guild::parse_guild_event(&[0x10, 1, b'A', 0], true).map(|e| e.0),
        Some(GuildEventKind::Online)
    );
    assert_eq!(guild::parse_guild_event(&[0x09, 0], false), None);
    assert_eq!(GuildEventKind::Removed.config_key(), "removed");
}

fn joined(name: &str) -> Vec<String> {
    vec![name.to_owned()]
}

#[test]
fn own_and_empty_events_are_ignored() {
    let snap = guild::GuildSnapshot::default();
    let o = guild::event_outcome(GuildEventKind::Joined, &joined("BOTCHAR"), "Botchar", &snap, None);
    assert!(!o.notify && !o.refresh);
    let o = guild::event_outcome(GuildEventKind::Motd, &joined("Botchar"), "Botchar", &snap, None);
    assert!(
        o.notify && o.refresh,
        "the MOTD names its setter, who may be the bot"
    );
    let o = guild::event_outcome(GuildEventKind::Left, &[" ".to_owned()], "Botchar", &snap, None);
    assert!(!o.notify && !o.refresh);
    let o = guild::event_outcome(GuildEventKind::Left, &joined("Faust"), "Botchar", &snap, None);
    assert!(o.notify && o.refresh && o.whisper.is_none());
}

fn roster_with_bot(level: u8) -> guild::GuildSnapshot {
    let mut snap = guild::GuildSnapshot::default();
    snap.members.insert(
        1,
        GuildMember {
            name: "Botchar".into(),
            online: true,
            class: 8,
            level,
            zone: 1,
            last_logoff_days: 0.0,
            public_note: String::new(),
            officer_note: String::new(),
        },
    );
    snap
}

#[test]
fn welcome_whisper_needs_bot_level() {
    let welcome = wowchat::config::WelcomeMessageConfig {
        enabled: true,
        message: "Welcome, %user!".into(),
        min_level: 10,
    };
    let low = guild::event_outcome(
        GuildEventKind::Joined,
        &joined("Faust"),
        "Botchar",
        &roster_with_bot(9),
        Some(&welcome),
    );
    assert_eq!(low.whisper, None);
    assert_eq!(low.whisper_refused, Some((9, 10)));
    let ok = guild::event_outcome(
        GuildEventKind::Joined,
        &joined("Faust"),
        "Botchar",
        &roster_with_bot(10),
        Some(&welcome),
    );
    assert_eq!(
        ok.whisper,
        Some(("Faust".to_owned(), "Welcome, Faust!".to_owned()))
    );
    let off = wowchat::config::WelcomeMessageConfig {
        enabled: false,
        ..welcome
    };
    let none = guild::event_outcome(
        GuildEventKind::Joined,
        &joined("Faust"),
        "Botchar",
        &roster_with_bot(80),
        Some(&off),
    );
    assert_eq!((none.whisper, none.whisper_refused), (None, None));
}

#[test]
fn hourly_text_unescapes() {
    assert_eq!(guild::hourly_text(r#"it\'s \"here\" \\o/"#), r#"it's "here" \o/"#);
}

#[test]
fn achievement_chat_carries_the_id() {
    let mut b = vec![chat::tp::GUILD_ACHIEVEMENT];
    b.extend_from_slice(&0i32.to_le_bytes());
    b.extend_from_slice(&0x42u64.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&0x42u64.to_le_bytes());
    b.extend_from_slice(&3i32.to_le_bytes());
    b.extend_from_slice(b"%s\0");
    b.push(0);
    b.extend_from_slice(&1234u32.to_le_bytes());
    assert_eq!(chat::parse_guild_achievement_wotlk(&b), Some((0x42, 1234)));
    b[0] = chat::tp::GUILD;
    assert_eq!(chat::parse_guild_achievement_wotlk(&b), None);
}
