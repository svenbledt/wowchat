//! Every card the bot builds must pass twilight's own checks, which run before a request is sent.

use wowchat::bridge::details::{Report, render};
use wowchat::discord::cards::{self, Card, Player};
use wowchat::game::chat::tp;

fn assert_valid(cards: &[Card], what: &str) {
    assert!(!cards.is_empty(), "{what}: no cards");
    for (i, card) in cards.iter().enumerate() {
        if let Err(e) = twilight_validate::message::components(std::slice::from_ref(card), true) {
            panic!("{what}, card {i}: {e}");
        }
    }
}

#[test]
fn long_online_list_is_valid() {
    let lines: Vec<String> = (0..80)
        .map(|i| {
            cards::online_line(
                &format!("Member{i:02}xx"),
                80,
                "Witch Doctor",
                "The Storm Peaks: Brunnhildar Village",
            )
        })
        .collect();
    let mut list = cards::guild_online(Some("Forge"), &lines);
    cards::add_button(&mut list, "Refresh", "online:refresh");
    assert!(list.len() > 1, "80 members need several cards");
    assert_valid(&list, "online list");
}

#[test]
fn long_details_report_is_valid() {
    let rows: Vec<String> = (1..=40)
        .map(|i| {
            format!(
                "{i}. {}-Realmname-Server ......... 12.34M (123.4K, 12.3%)",
                "Characterly"
            )
        })
        .collect();
    let report = Report {
        key: (tp::GUILD, None),
        sender: "Faust".into(),
        header: "Details!: Damage Done for The Lich King [12:34 EF]".into(),
        rows,
    };
    assert_valid(&render(&report), "details report");
}

#[test]
fn player_and_event_cards_are_valid() {
    let p = Player {
        name: "Faust",
        guild: "Forge",
        level: 80,
        class: "Hunter",
        race: Some("Orc"),
        zone: "Dalaran",
    };
    assert_valid(
        &[cards::online_player(&p, Some("https://example.org/hunter.png"))],
        "online player",
    );
    assert_valid(&[cards::offline_member(&p, 3.5, None)], "offline member");
    assert_valid(&[cards::not_found("Nobody")], "not found");
    assert_valid(&[cards::event(cards::ONLINE, &"x".repeat(255))], "event");
    assert_valid(
        &[cards::achievement(
            "Faust has earned [[Level 10]](https://example.org)",
            Some("https://example.org"),
        )],
        "achievement",
    );
}
