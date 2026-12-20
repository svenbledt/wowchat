use std::collections::{HashMap, HashSet};

use wowchat::bridge::links::LinkResolver;
use wowchat::bridge::text::{
    apply_format, escape_markdown, should_send_directly, split_for_discord, split_for_wow,
    strip_color_coding, webhook_format,
};
use wowchat::config::Expansion;

#[test]
fn formats_like_scala() {
    assert_eq!(
        apply_format("[%user]: %message", "12:00:00", "Baesic", "hi", ""),
        "[Baesic]: hi"
    );
    assert_eq!(
        apply_format("%time [%target] %user: %message", "12:00:00", "A", "b", "world"),
        "12:00:00 [world] A: b"
    );
}

#[test]
fn markdown_is_escaped() {
    assert_eq!(escape_markdown("a_b*c`d~e"), "a\\_b\\*c\\`d\\~e");
    assert_eq!(escape_markdown("@everyone"), "@everyone");
}

#[test]
fn color_codes_are_stripped() {
    assert_eq!(strip_color_coding("|cffff0000Red|r and |cff00ff00"), "Red and ");
    assert_eq!(strip_color_coding("costs $5"), "costs $5");
}

#[test]
fn item_links_resolve() {
    let none = HashMap::new();
    let link = "|cff1eff00|Hitem:2589:0:0:0:0:0:0:0:80|h[Linen Cloth]|h|r";
    let r = LinkResolver::new(Expansion::Wotlk, None, &none);
    assert_eq!(
        r.resolve(link),
        "[[Linen Cloth]](http://wotlk-twinhead.twinstar.cz?item=2589)"
    );
    let templates = HashMap::from([(
        "item".to_owned(),
        "https://coa-development.org/items/{id}".to_owned(),
    )]);
    let r = LinkResolver::new(Expansion::Wotlk, Some("https://db.example"), &templates);
    assert_eq!(
        r.resolve(link),
        "[[Linen Cloth]](https://coa-development.org/items/2589)"
    );
    let r = LinkResolver::new(Expansion::Wotlk, Some(""), &none);
    assert_eq!(
        r.resolve(link),
        "[[Linen Cloth]](http://wotlk-twinhead.twinstar.cz?item=2589)"
    );
    let r = LinkResolver::new(Expansion::Vanilla, None, &none);
    assert_eq!(r.resolve(link), "[[Linen Cloth]](http://classicdb.ch?item=2589)");
}

#[test]
fn trade_link_resolves_then_colors_strip() {
    let none = HashMap::new();
    let r = LinkResolver::new(Expansion::Wotlk, None, &none);
    let out = strip_color_coding(&r.resolve("|cffffd000|Htrade:45357:450:450:23:0|h[Inscription]|h|r"));
    assert_eq!(
        out,
        "[[Inscription]](http://wotlk-twinhead.twinstar.cz?spell=45357)"
    );
}

#[test]
fn webhook_format_drops_the_leading_name() {
    assert_eq!(webhook_format("[%user]: %message"), "%message");
    assert_eq!(webhook_format("[%user] %message"), "%message");
    assert_eq!(webhook_format("%time %user: %message"), "%time %user: %message");
}

#[test]
fn wow_split_respects_utf8_and_255_bytes() {
    let fmt = "[%user]: %message";
    let lens = |m: &str| {
        split_for_wow(fmt, "", "Bob", m)
            .iter()
            .map(|p| {
                assert!(p.len() <= 255, "{} bytes", p.len());
                p.trim_start_matches("[Bob]: ").chars().count()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(lens(&"a".repeat(300)), [248, 52]);
    assert_eq!(lens(&"ä".repeat(200)), [124, 76]);
    assert_eq!(split_for_wow(fmt, "", "Bob", "hi"), ["[Bob]: hi"]);
    assert_eq!(split_for_wow(fmt, "", "Bob", ""), Vec::<String>::new());
}

#[test]
fn wow_split_prefers_spaces() {
    let msg = format!("{} {}", "a".repeat(200), "b".repeat(100));
    let parts = split_for_wow("%message", "", "Bob", &msg);
    assert_eq!(parts, ["a".repeat(200), "b".repeat(100)]);
}

#[test]
fn dot_guard() {
    assert_eq!(
        split_for_wow("%message", "", "Bob", ".server info"),
        [" .server info"]
    );
}

#[test]
fn dot_commands() {
    let empty = HashSet::new();
    let list: HashSet<String> = ["server info", "lookup *"].map(str::to_owned).into();
    assert!(should_send_directly(".anything", true, &empty));
    assert!(should_send_directly(".server info", true, &list));
    assert!(should_send_directly(".Lookup item x", true, &list));
    assert!(!should_send_directly(".gm on", true, &list));
    assert!(!should_send_directly(".server info", false, &list));
    assert!(!should_send_directly("server info", true, &empty));
}

#[test]
fn discord_split_at_2000_chars() {
    let text = "word ".repeat(500);
    let parts = split_for_discord(&text);
    assert_eq!(parts.len(), 2);
    assert!(
        parts
            .iter()
            .all(|p| p.chars().count() <= 2000 && !p.starts_with(' '))
    );
    assert_eq!(split_for_discord("short"), ["short"]);
    assert_eq!(split_for_discord(&"x".repeat(2001)).len(), 2);
}
