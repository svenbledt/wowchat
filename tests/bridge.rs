use std::collections::HashMap;
use std::sync::Arc;

use wowchat::bridge::{Action, Bridge, Routes};
use wowchat::config::{Config, load};
use wowchat::discord::{Directory, DiscordCommand, IncomingMessage, Names};
use wowchat::game::chat::tp;
use wowchat::game::{ChatMessage, GameCommand, GameEvent};

struct FakeDirectory;

impl Directory for FakeDirectory {
    fn text_channels(&self) -> Vec<(u64, String)> {
        vec![(10, "guild-chat".to_owned()), (11, "officers".to_owned())]
    }
    fn channel_members(&self, _channel_id: u64) -> (Names, Names) {
        (
            vec![("Trojan".to_owned(), 1), ("Troll Lord".to_owned(), 2)],
            vec![("trojan_".to_owned(), 1), ("trolllord".to_owned(), 2)],
        )
    }
    fn roles(&self) -> Names {
        Vec::new()
    }
    fn emoji(&self, _lower_name: &str) -> Option<(u64, bool)> {
        None
    }
    fn bot_avatar_url(&self) -> Option<String> {
        Some("https://cdn/bot.png".to_owned())
    }
}

fn config(extra: &[(&str, &str)]) -> Config {
    let mut map: HashMap<String, String> = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "bot"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "Botchar"),
        ("WOW_REALMLIST", "logon.example.org"),
        ("WOW_REALM", "Realm"),
        ("GUILD_CHAT_CHANNEL_ID", "guild-chat"),
        ("OFFICER_CHAT_CHANNEL_ID", "11"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    map.extend(extra.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
    match load(None, &|k: &str| map.get(k).cloned()) {
        Ok(c) => c,
        Err(e) => panic!("config: {e}"),
    }
}

fn ready_bridge(cfg: Config) -> Bridge {
    let mut bridge = Bridge::new(Arc::new(cfg));
    let dir: Arc<dyn Directory> = Arc::new(FakeDirectory);
    let unmatched = bridge.on_ready(dir);
    assert_eq!(unmatched, Vec::<String>::new());
    bridge
}

fn chat(tp: u8, sender: Option<&str>, class: Option<u8>, text: &str) -> GameEvent {
    GameEvent::Chat(ChatMessage {
        tp,
        lang: 0,
        sender_guid: 1,
        sender: sender.map(str::to_owned),
        sender_class: class,
        channel: None,
        text: text.to_owned(),
    })
}

fn incoming(channel_id: u64, author: &str, text: &str) -> IncomingMessage {
    IncomingMessage {
        channel_id,
        channel_name: "guild-chat".to_owned(),
        author_name: author.to_owned(),
        text: text.to_owned(),
        attachments: Vec::new(),
        reply_to: None,
    }
}

fn in_world(bridge: &mut Bridge) {
    bridge.on_game(&GameEvent::Connected {
        realm: "Realm".to_owned(),
    });
    bridge.on_game(&GameEvent::InWorld {
        character: "Botchar".to_owned(),
    });
}

fn posted_to(actions: &[Action]) -> Vec<u64> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Discord(
                DiscordCommand::Relay { channel_id, .. } | DiscordCommand::Post { channel_id, .. },
            ) => Some(*channel_id),
            _ => None,
        })
        .collect()
}

#[test]
fn routes_match_name_and_id() {
    let cfg = config(&[]);
    let (_, unmatched) = Routes::build(&cfg, &FakeDirectory.text_channels());
    assert_eq!(unmatched, Vec::<String>::new());
    let mut bridge = ready_bridge(cfg);
    assert_eq!(
        posted_to(&bridge.on_game(&chat(tp::GUILD, Some("A"), None, "x"))),
        [10]
    );
    assert_eq!(
        posted_to(&bridge.on_game(&chat(tp::OFFICER, Some("A"), None, "x"))),
        [11]
    );
}

#[test]
fn unmatched_channel_is_reported() {
    let cfg = config(&[("OFFICER_CHAT_CHANNEL_ID", "nope")]);
    let (_, unmatched) = Routes::build(&cfg, &FakeDirectory.text_channels());
    assert_eq!(unmatched, ["nope"]);
}

#[test]
fn second_ready_replaces_routes() {
    let mut bridge = ready_bridge(config(&[]));
    let dir: Arc<dyn Directory> = Arc::new(FakeDirectory);
    bridge.on_ready(dir);
    assert_eq!(bridge.on_game(&chat(tp::GUILD, Some("A"), None, "x")).len(), 1);
}

#[test]
fn guild_line_relays_with_icon() {
    let mut bridge = ready_bridge(config(&[]));
    let actions = bridge.on_game(&chat(tp::GUILD, Some("Baesic"), Some(8), "hi"));
    assert_eq!(
        actions,
        [Action::Discord(DiscordCommand::Relay {
            channel_id: 10,
            username: "Baesic".to_owned(),
            avatar_url: Some(
                "https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/mage.png"
                    .to_owned()
            ),
            text: "hi".to_owned(),
            fallback_text: "[Baesic]: hi".to_owned(),
        })]
    );
}

#[test]
fn unknown_class_uses_the_bot_avatar_and_base_gets_a_slash() {
    let mut bridge = ready_bridge(config(&[("CLASS_ICON_BASE_URL", "https://icons.example")]));
    let avatar = |actions: Vec<Action>| match actions.first() {
        Some(Action::Discord(DiscordCommand::Relay { avatar_url, .. })) => avatar_url.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        avatar(bridge.on_game(&chat(tp::GUILD, Some("A"), Some(8), "x"))).as_deref(),
        Some("https://icons.example/mage.png")
    );
    assert_eq!(
        avatar(bridge.on_game(&chat(tp::GUILD, Some("A"), None, "x"))).as_deref(),
        Some("https://cdn/bot.png")
    );
}

#[test]
fn webhook_relay_off_posts_formatted() {
    let mut bridge = ready_bridge(config(&[("DISCORD_WEBHOOK_RELAY", "0")]));
    assert_eq!(
        bridge.on_game(&chat(tp::GUILD, Some("Baesic"), Some(8), "a_b")),
        [Action::Discord(DiscordCommand::Post {
            channel_id: 10,
            text: "[Baesic]: a\\_b".to_owned()
        })]
    );
}

#[test]
fn system_line_posts() {
    let mut bridge = ready_bridge(config(&[("SYSTEM_MESSAGES_ENABLED", "1")]));
    assert_eq!(
        bridge.on_game(&chat(tp::SYSTEM, None, None, "Welcome")),
        [Action::Discord(DiscordCommand::Post {
            channel_id: 10,
            text: "[SYSTEM]: Welcome".to_owned()
        })]
    );
    let mut bridge = ready_bridge(config(&[]));
    assert_eq!(
        bridge.on_game(&chat(tp::SYSTEM, None, None, "Welcome")),
        Vec::<Action>::new()
    );
}

#[test]
fn discord_line_to_guild() {
    let mut bridge = ready_bridge(config(&[]));
    assert_eq!(
        bridge.on_discord(&incoming(10, "Trojan", "hello")),
        Vec::<Action>::new()
    );
    in_world(&mut bridge);
    assert_eq!(
        bridge.on_discord(&incoming(10, "Trojan", "hello")),
        [Action::Game(GameCommand::SendChat {
            tp: tp::GUILD,
            text: "[Trojan]: hello".to_owned(),
            target: None
        })]
    );
}

#[test]
fn attachments_follow_the_text() {
    let mut bridge = ready_bridge(config(&[]));
    in_world(&mut bridge);
    let mut m = incoming(10, "Trojan", "");
    m.attachments = vec!["https://cdn/a.png".to_owned()];
    assert_eq!(
        bridge.on_discord(&m),
        [Action::Game(GameCommand::SendChat {
            tp: tp::GUILD,
            text: "[Trojan]: https://cdn/a.png".to_owned(),
            target: None
        })]
    );
    assert_eq!(
        bridge.on_discord(&incoming(10, "Trojan", "")),
        Vec::<Action>::new(),
        "empty content"
    );
}

#[test]
fn reply_prefixes_name() {
    let mut bridge = ready_bridge(config(&[]));
    in_world(&mut bridge);
    let mut m = incoming(10, "Trojan", "hello");
    m.reply_to = Some("Baesic".to_owned());
    assert_eq!(
        bridge.on_discord(&m),
        [Action::Game(GameCommand::SendChat {
            tp: tp::GUILD,
            text: "[Trojan]: @Baesic hello".to_owned(),
            target: None
        })]
    );
}

#[test]
fn pipe_in_name_is_doubled() {
    let mut bridge = ready_bridge(config(&[]));
    in_world(&mut bridge);
    assert_eq!(
        bridge.on_discord(&incoming(10, "A|B", "x")),
        [Action::Game(GameCommand::SendChat {
            tp: tp::GUILD,
            text: "[A||B]: x".to_owned(),
            target: None
        })]
    );
}

#[test]
fn filtered_line_is_not_sent() {
    let mut bridge = ready_bridge(config(&[]));
    in_world(&mut bridge);
    assert_eq!(
        bridge.on_game(&chat(tp::GUILD, Some("A"), None, ">> join <<")),
        Vec::<Action>::new()
    );
    assert_eq!(
        bridge.on_discord(&incoming(10, "Trojan", ">> join <<")),
        Vec::<Action>::new()
    );
}

#[test]
fn tag_error_whispers_sender() {
    let mut cfg = config(&[]);
    cfg.discord.enable_tag_failed_notifications = true;
    let mut bridge = ready_bridge(cfg);
    let error = "Your tag @tro matches multiple channel members: Trojan, Troll Lord, trojan_, trolllord. Be more specific in your tag!";
    let actions = bridge.on_game(&chat(tp::GUILD, Some("Baesic"), None, "@tro hi"));
    assert_eq!(actions.len(), 3, "{actions:?}");
    assert_eq!(
        actions[1],
        Action::Game(GameCommand::SendChat {
            tp: tp::WHISPER,
            text: error.to_owned(),
            target: Some("Baesic".to_owned())
        })
    );
    assert_eq!(
        actions[2],
        Action::Discord(DiscordCommand::Post {
            channel_id: 10,
            text: error.to_owned()
        })
    );
}

#[test]
fn disconnect_after_world_posts_system_line() {
    let mut bridge = ready_bridge(config(&[("SYSTEM_MESSAGES_ENABLED", "1")]));
    let reason = || GameEvent::Disconnected {
        reason: "x".to_owned(),
    };
    assert_eq!(
        bridge.on_game(&reason()),
        [Action::Discord(DiscordCommand::Presence(
            "Connecting...".to_owned()
        ))]
    );
    in_world(&mut bridge);
    assert_eq!(
        bridge.on_game(&reason()),
        [
            Action::Discord(DiscordCommand::Presence("Connecting...".to_owned())),
            Action::Discord(DiscordCommand::Post {
                channel_id: 10,
                text: "[SYSTEM]: Disconnected from server!".to_owned()
            })
        ]
    );
}

#[test]
fn presence_follows_the_game() {
    let mut bridge = ready_bridge(config(&[]));
    bridge.on_game(&GameEvent::Connected {
        realm: "Realm".to_owned(),
    });
    assert_eq!(
        bridge.on_game(&GameEvent::InWorld {
            character: "Botchar".to_owned()
        }),
        [Action::Discord(DiscordCommand::Presence("Realm".to_owned()))]
    );
    assert_eq!(
        bridge.on_game(&GameEvent::LoginRefused {
            reason: "x".to_owned()
        }),
        [Action::Discord(DiscordCommand::Presence(
            "Login refused".to_owned()
        ))]
    );
}

use wowchat::game::guild::{GuildEventKind, GuildSnapshot};

fn guild_event(kind: GuildEventKind, strings: &[&str]) -> GameEvent {
    GameEvent::GuildEvent {
        kind,
        strings: strings.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn card_texts(actions: &[Action]) -> Vec<(u64, String)> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Discord(DiscordCommand::Cards { channel_id, cards }) => Some((*channel_id, cards)),
            _ => None,
        })
        .flat_map(|(id, cards)| {
            cards.iter().map(move |c| {
                let v = serde_json::to_value(c).unwrap_or_default();
                (
                    id,
                    v["components"][0]["content"].as_str().unwrap_or("").to_owned(),
                )
            })
        })
        .collect()
}

#[test]
fn guild_text_replacements() {
    use wowchat::bridge::guild_text;
    assert_eq!(
        guild_text(
            GuildEventKind::Promoted,
            &["A".into(), "B".into(), "Officer".into()],
            "[%user] has promoted [%target] to [%rank].",
            "12:00:00"
        ),
        "[A] has promoted [B] to [Officer]."
    );
    assert_eq!(
        guild_text(
            GuildEventKind::Removed,
            &["Kicked".into(), "Kicker".into()],
            "[%target] kicked by [%user] at %time",
            "12:00:00"
        ),
        "[Kicked] kicked by [Kicker] at 12:00:00"
    );
    assert_eq!(
        guild_text(GuildEventKind::Promoted, &["A".into()], "%target|%rank", "t"),
        "|"
    );
}

#[test]
fn event_posts_a_card_to_the_guild_routes() {
    let mut bridge = ready_bridge(config(&[]));
    let actions = bridge.on_game(&guild_event(GuildEventKind::Joined, &["Faust"]));
    assert_eq!(
        card_texts(&actions),
        [(10, "[Faust] has joined the guild.".to_owned())]
    );
    assert_eq!(
        bridge.on_game(&guild_event(GuildEventKind::Online, &["Faust"])),
        Vec::<Action>::new(),
        "online is off by default"
    );
}

#[test]
fn event_goes_to_its_own_channel_when_set() {
    let mut cfg = config(&[]);
    if let Some(n) = cfg.guild.notifications.get_mut("joined") {
        n.channel = Some("officers".into());
    }
    let mut bridge = ready_bridge(cfg);
    let actions = bridge.on_game(&guild_event(GuildEventKind::Joined, &["Faust"]));
    assert_eq!(card_texts(&actions).first().map(|t| t.0), Some(11));
}

#[test]
fn achievement_card_links_the_achievement() {
    let mut bridge = ready_bridge(config(&[]));
    let actions = bridge.on_game(&GameEvent::Achievement {
        name: "Faust".into(),
        id: 6,
    });
    let texts = card_texts(&actions);
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].0, 10);
    assert!(
        texts[0]
            .1
            .starts_with("Faust has earned the achievement [[Level 10]]("),
        "{}",
        texts[0].1
    );
    let mut off = ready_bridge(config(&[("ACHIEVEMENT_ANNOUNCEMENTS_ENABLED", "0")]));
    assert_eq!(
        off.on_game(&GameEvent::Achievement {
            name: "Faust".into(),
            id: 6
        }),
        Vec::<Action>::new()
    );
}

#[test]
fn snapshot_before_ready_is_applied_later() {
    let mut bridge = Bridge::new(Arc::new(config(&[])));
    assert_eq!(
        bridge.on_game(&GameEvent::Guild(Arc::new(GuildSnapshot::default()))),
        [Action::Discord(DiscordCommand::Presence(
            "0 guildies online".into()
        ))],
        "only the presence: no routes to post to yet"
    );
    assert_eq!(
        bridge.on_game(&guild_event(GuildEventKind::Joined, &["Faust"])),
        Vec::<Action>::new(),
        "no routes yet"
    );
    let dir: Arc<dyn Directory> = Arc::new(FakeDirectory);
    bridge.on_ready(dir);
    assert_eq!(
        card_texts(&bridge.on_game(&guild_event(GuildEventKind::Joined, &["Faust"]))).len(),
        1
    );
}
