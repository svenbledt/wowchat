use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use wowchat::bridge::details::{Collector, Offer, Report, render};
use wowchat::bridge::{Action, Bridge};
use wowchat::config::{Config, FiltersConfig, load};
use wowchat::discord::{Directory, DiscordCommand, Names};
use wowchat::game::chat::tp;
use wowchat::game::{ChatMessage, GameEvent};

const HEADER: &str = "Details!: Damage Done for Lich King [02:11]";
const KEY: (u8, Option<String>) = (tp::GUILD, None);

fn offer(c: &mut Collector, text: &str, at: Instant) -> Offer {
    c.offer(&KEY, "Faust", text, at)
}

#[test]
fn header_starts_rows_append() {
    let t = Instant::now();
    let mut c = Collector::default();
    assert_eq!(
        offer(&mut c, HEADER, t),
        Offer {
            flushed: None,
            swallow: true
        }
    );
    for i in 1..=3 {
        assert_eq!(
            offer(&mut c, &format!("{i}. P{i} 1.0K"), t + Duration::from_secs(i)),
            Offer {
                flushed: None,
                swallow: true
            }
        );
    }
    assert_eq!(
        c.due(t + Duration::from_millis(7_999)),
        Vec::<Report>::new(),
        "every row restarts the wait"
    );
    let due = c.due(t + Duration::from_secs(8));
    assert_eq!(due.len(), 1);
    assert_eq!(
        (due[0].sender.as_str(), due[0].header.as_str(), due[0].rows.len()),
        ("Faust", HEADER, 3)
    );
    assert_eq!(c.due(t + Duration::from_secs(60)), Vec::<Report>::new());
}

#[test]
fn ordinary_line_flushes_the_report_first() {
    let t = Instant::now();
    let mut c = Collector::default();
    offer(&mut c, HEADER, t);
    offer(&mut c, "1. Faust 1.2M", t);
    let o = offer(&mut c, "gg", t);
    assert!(!o.swallow);
    assert_eq!(o.flushed.map(|r| r.rows), Some(vec!["1. Faust 1.2M".to_owned()]));
    assert_eq!(
        offer(&mut c, "1. not a report", t),
        Offer {
            flushed: None,
            swallow: false
        }
    );
    let other = c.offer(&KEY, "Abe", "1. Abe 5", t);
    assert!(!other.swallow, "reports are per sender");
}

#[test]
fn new_header_flushes_the_old_report() {
    let t = Instant::now();
    let mut c = Collector::default();
    offer(&mut c, HEADER, t);
    let o = offer(&mut c, "Details!: Healing Done", t);
    assert!(o.swallow);
    assert_eq!(o.flushed.map(|r| r.header), Some(HEADER.to_owned()));
}

#[test]
fn rows_cap_at_forty() {
    let t = Instant::now();
    let mut c = Collector::default();
    offer(&mut c, HEADER, t);
    for i in 1..=40 {
        assert!(offer(&mut c, &format!("{i}. P 1"), t).swallow);
    }
    let o = offer(&mut c, "41. P 1", t);
    assert!(!o.swallow);
    assert_eq!(o.flushed.map(|r| r.rows.len()), Some(40));
}

fn texts(card: &Value) -> Vec<String> {
    card["components"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["content"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn render_damage_report() {
    let report = Report {
        key: KEY,
        sender: "Faust".into(),
        header: HEADER.into(),
        rows: vec![
            "1. Faust ...... 1.2M (45.1K, 30%)".into(),
            "4. Mr_X 2".into(),
            "weird row".into(),
        ],
    };
    let cards = render(&report);
    assert_eq!(cards.len(), 1);
    let v = serde_json::to_value(&cards[0]).unwrap_or_default();
    assert_eq!(v["accent_color"], 0xC0_392B);
    assert_eq!(
        texts(&v),
        [
            "## ⚔️ Damage Done\n**Lich King**  ·  02:11",
            "🥇 **Faust**  ·  **1.2M**  ·  45.1K  ·  30%\n`4.` **Mr\\_X**  ·  **2**\nweird row",
            "-# Details! report by Faust  ·  3 entries",
        ]
    );
    let empty = Report {
        key: KEY,
        sender: "A#b".into(),
        header: "Details!: Healing Done".into(),
        rows: Vec::new(),
    };
    let v = serde_json::to_value(&render(&empty)[0]).unwrap_or_default();
    assert_eq!(v["accent_color"], 0x2E_CC71);
    assert_eq!(
        texts(&v),
        ["## 💚 Healing Done", "No entries.", "-# Details! report by A\\#b"]
    );
}

#[test]
fn long_report_splits_into_cards() {
    let rows: Vec<String> = (1..=40)
        .map(|i| format!("{i}. {} 1.0M", "N".repeat(120)))
        .collect();
    let cards = render(&Report {
        key: KEY,
        sender: "Faust".into(),
        header: HEADER.into(),
        rows,
    });
    assert_eq!(cards.len(), 3, "about 5800 characters at 2000 per card");
    let all: Vec<Vec<String>> = cards
        .iter()
        .map(|c| texts(&serde_json::to_value(c).unwrap_or_default()))
        .collect();
    assert!(
        all[0][0].starts_with("## ⚔️") && all[0].len() == 2,
        "{:?}",
        all[0]
    );
    assert_eq!(all[1].len(), 1, "a middle card has only rows");
    assert!(all[2].last().is_some_and(|f| f.ends_with("40 entries")) && all[2].len() == 2);
    let rows: usize = all
        .iter()
        .map(|t| {
            t.iter()
                .filter(|x| !x.starts_with("##") && !x.starts_with("-#"))
                .map(|x| x.lines().count())
                .sum::<usize>()
        })
        .sum();
    assert_eq!(rows, 40, "no row is lost between cards");
}

struct Dir;

impl Directory for Dir {
    fn text_channels(&self) -> Vec<(u64, String)> {
        vec![(10, "guild-chat".to_owned())]
    }
    fn channel_members(&self, _: u64) -> (Names, Names) {
        (Vec::new(), Vec::new())
    }
    fn roles(&self) -> Names {
        Vec::new()
    }
    fn emoji(&self, _: &str) -> Option<(u64, bool)> {
        None
    }
    fn bot_avatar_url(&self) -> Option<String> {
        None
    }
}

fn bridge(extra: &[(&str, &str)], tweak: impl FnOnce(&mut Config)) -> Bridge {
    let mut map: HashMap<String, String> = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "bot"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "Botchar"),
        ("WOW_REALMLIST", "logon.example.org"),
        ("WOW_REALM", "Realm"),
        ("GUILD_CHAT_CHANNEL_ID", "guild-chat"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    map.extend(extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    let mut cfg: Config = match load(None, &|k: &str| map.get(k).cloned()) {
        Ok(c) => c,
        Err(e) => panic!("config: {e}"),
    };
    tweak(&mut cfg);
    let mut b = Bridge::new(Arc::new(cfg));
    let dir: Arc<dyn Directory> = Arc::new(Dir);
    b.on_ready(dir);
    b
}

fn say(b: &mut Bridge, text: &str) -> Vec<Action> {
    b.on_game(&GameEvent::Chat(ChatMessage {
        tp: tp::GUILD,
        lang: 0,
        sender_guid: 1,
        sender: Some("Faust".into()),
        sender_class: None,
        channel: None,
        text: text.into(),
    }))
}

fn kinds(actions: &[Action]) -> Vec<&'static str> {
    actions
        .iter()
        .map(|a| match a {
            Action::Discord(DiscordCommand::Cards { channel_id: 10, .. }) => "cards",
            Action::Discord(DiscordCommand::Relay { .. } | DiscordCommand::Post { .. }) => "line",
            _ => "other",
        })
        .collect()
}

#[test]
fn report_is_posted_as_cards_then_the_next_line() {
    let mut b = bridge(&[], |_| {});
    assert_eq!(kinds(&say(&mut b, HEADER)), Vec::<&str>::new());
    assert_eq!(kinds(&say(&mut b, "1. Faust 1.2M")), Vec::<&str>::new());
    assert_eq!(kinds(&say(&mut b, "gg")), ["cards", "line"]);
    say(&mut b, HEADER);
    assert_eq!(
        kinds(&b.on_tick(Instant::now() + Duration::from_secs(6))),
        ["cards"]
    );
}

#[test]
fn filtered_report_is_not_posted() {
    let mut b = bridge(&[], |c| {
        c.filters = Some(FiltersConfig {
            enabled: true,
            patterns: vec!["(?s).*Lich King.*".into()],
        });
    });
    say(&mut b, HEADER);
    assert_eq!(
        kinds(&b.on_tick(Instant::now() + Duration::from_secs(6))),
        Vec::<&str>::new()
    );
}

#[test]
fn disabled_reports_relay_lines() {
    let mut b = bridge(&[("DETAILS_REPORTS_ENABLED", "0")], |_| {});
    assert_eq!(kinds(&say(&mut b, HEADER)), ["line"]);
}
