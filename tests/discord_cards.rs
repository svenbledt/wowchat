use serde_json::{Value, json};
use wowchat::discord::cards::{self, Player};

fn v(c: &cards::Card) -> Value {
    serde_json::to_value(c).unwrap_or_default()
}

fn texts(card: &Value) -> Vec<String> {
    let mut out = Vec::new();
    collect(card, &mut out);
    out
}

fn collect(v: &Value, out: &mut Vec<String>) {
    if let Some(c) = v.get("content").and_then(Value::as_str) {
        out.push(c.to_owned());
    }
    for key in ["components", "accessory"] {
        match v.get(key) {
            Some(Value::Array(items)) => items.iter().for_each(|i| collect(i, out)),
            Some(item @ Value::Object(_)) => collect(item, out),
            _ => {}
        }
    }
}

fn faust() -> Player<'static> {
    Player {
        name: "Baesic",
        guild: "Forge",
        level: 80,
        class: "Mage",
        race: Some("Human"),
        zone: "Dalaran",
    }
}

#[test]
fn online_player_card() {
    let c = v(&cards::online_player(&faust(), None));
    assert_eq!(c["type"], json!(17));
    assert_eq!(c["accent_color"], json!(0x2E_CC71));
    assert_eq!(
        texts(&c),
        [
            "## Baesic\n<Forge>",
            "**Level** 80  ·  **Class** Mage  ·  **Race** Human\n**Zone** Dalaran",
            "-# 🟢 Online"
        ]
    );
}

#[test]
fn icon_goes_beside_the_header() {
    let c = v(&cards::online_player(&faust(), Some("https://x/mage.png")));
    let section = &c["components"][0];
    assert_eq!(section["type"], json!(9));
    assert_eq!(section["accessory"]["media"]["url"], json!("https://x/mage.png"));
    assert_eq!(section["components"][0]["content"], json!("## Baesic\n<Forge>"));
}

#[test]
fn offline_member_card() {
    let c = v(&cards::offline_member(&faust(), 1.5, None));
    assert_eq!(c["accent_color"], json!(0x95_A5A6));
    assert_eq!(
        texts(&c)[1],
        "**Level** 80  ·  **Class** Mage\n**Last seen** 1 day, 12 hours, 0 minutes ago in Dalaran"
    );
    assert_eq!(texts(&c)[2], "-# ⚫ Offline");
}

#[test]
fn online_member_card_has_no_race() {
    let mut p = faust();
    p.race = None;
    let c = v(&cards::online_player(&p, None));
    assert_eq!(texts(&c)[1], "**Level** 80  ·  **Class** Mage\n**Zone** Dalaran");
}

#[test]
fn last_seen_parts() {
    assert_eq!(cards::last_seen(0.0), "0 minutes");
    assert_eq!(cards::last_seen(1.0 / 1440.0 + 1e-6), "1 minute");
    assert_eq!(cards::last_seen(2.5), "2 days, 12 hours, 0 minutes");
}

#[test]
fn not_found_card() {
    let c = v(&cards::not_found("A_b"));
    assert_eq!(c["accent_color"], json!(0xE7_4C3C));
    assert_eq!(texts(&c), ["No player named **A\\_b** is currently playing."]);
}

#[test]
fn online_list_is_chunked() {
    let lines: Vec<String> = (0..80).map(|i| format!("{i:02}{}", "x".repeat(58))).collect();
    let cs: Vec<Value> = cards::guild_online(Some("Forge"), &lines).iter().map(v).collect();
    assert!(cs.len() > 1);
    let all: Vec<Vec<String>> = cs.iter().map(texts).collect();
    assert!(all.iter().flatten().all(|t| t.chars().count() <= 3500));
    assert_eq!(all[0][0], "## <Forge> online");
    assert_eq!(
        all.last().and_then(|t| t.last()).map(String::as_str),
        Some("-# 80 guildies online")
    );
    assert_eq!(all.iter().flatten().filter(|t| t.starts_with("## ")).count(), 1);
    assert_eq!(all.iter().flatten().filter(|t| t.starts_with("-# ")).count(), 1);
    assert!(cs.iter().all(|c| c["accent_color"] == json!(0x34_98DB)));
}

#[test]
fn empty_online_list() {
    let c = cards::guild_online(None, &[]);
    assert_eq!(
        texts(&v(&c[0])),
        [
            "## Guild members online",
            "Currently no guildies online.",
            "-# 0 guildies online"
        ]
    );
}

#[test]
fn online_line_format() {
    assert_eq!(
        cards::online_line("Fa_ust", 80, "Mage", "Dalaran"),
        "**Fa\\_ust**  ·  80 Mage  ·  Dalaran"
    );
}

#[test]
fn esc_escapes_markdown() {
    assert_eq!(cards::esc("*_~`|"), "\\*\\_\\~\\`|");
}

#[test]
fn event_and_achievement_cards() {
    let e = v(&cards::event(0x2E_CC71, "[Faust] has joined the guild."));
    assert_eq!(texts(&e), ["[Faust] has joined the guild."]);
    let a = v(&cards::achievement(
        "Faust has earned it!",
        Some("https://db/a/6"),
    ));
    let row = &a["components"][1];
    assert_eq!(row["type"], json!(1));
    assert_eq!(row["components"][0]["url"], json!("https://db/a/6"));
    assert_eq!(row["components"][0]["style"], json!(5));
}
