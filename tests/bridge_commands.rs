use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use wowchat::bridge::{Action, Bridge};
use wowchat::config::{Config, load};
use wowchat::discord::commands::{CommandReply, Kind, REFRESH_ONLINE, SlashCommand};
use wowchat::discord::{Directory, DiscordCommand, Names};
use wowchat::game::guild::{GuildMember, GuildSnapshot, WhoEntry};
use wowchat::game::{GameCommand, GameEvent};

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

fn config(extra: &[(&str, &str)]) -> Config {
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
    match load(None, &|k: &str| map.get(k).cloned()) {
        Ok(c) => c,
        Err(e) => panic!("config: {e}"),
    }
}

fn member(name: &str, online: bool, level: u8) -> GuildMember {
    GuildMember {
        name: name.into(),
        online,
        class: 8,
        level,
        zone: 1,
        last_logoff_days: 0.0,
        public_note: String::new(),
        officer_note: String::new(),
    }
}

fn snapshot(motd: Option<&str>) -> GuildSnapshot {
    let mut s = GuildSnapshot {
        name: "Forge".into(),
        motd: motd.map(str::to_owned),
        ..GuildSnapshot::default()
    };
    for (i, (n, o)) in [
        ("Faust", true),
        ("Botchar", true),
        ("Estella", false),
        ("Fanny", false),
        ("Abe", true),
    ]
    .iter()
    .enumerate()
    {
        s.members.insert(i as u64, member(n, *o, 80));
    }
    s
}

fn bridge(cfg: Config, in_world: bool) -> Bridge {
    let mut b = Bridge::new(Arc::new(cfg));
    let dir: Arc<dyn Directory> = Arc::new(Dir);
    b.on_ready(dir);
    if in_world {
        b.on_game(&GameEvent::InWorld {
            character: "Botchar".into(),
        });
        b.on_game(&GameEvent::Guild(Arc::new(snapshot(Some("Raid at 8")))));
    }
    b
}

fn cmd(name: &str, option: Option<&str>, kind: Kind) -> SlashCommand {
    SlashCommand {
        id: 1,
        app_id: 2,
        token: "tok".into(),
        guild: Some(3),
        channel_name: Some("guild-chat".into()),
        name: name.into(),
        option: option.map(str::to_owned),
        kind,
    }
}

fn replies(actions: &[Action]) -> Vec<CommandReply> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Discord(DiscordCommand::Respond { reply, .. }) => Some(reply.clone()),
            _ => None,
        })
        .collect()
}

fn card_texts(cards: &[wowchat::discord::cards::Card]) -> Vec<String> {
    let mut out = Vec::new();
    for c in cards {
        collect(&serde_json::to_value(c).unwrap_or_default(), &mut out);
    }
    out
}

fn collect(v: &Value, out: &mut Vec<String>) {
    if let Some(c) = v.get("content").and_then(Value::as_str) {
        out.push(c.to_owned());
    }
    if let Some(c) = v.get("custom_id").and_then(Value::as_str) {
        out.push(format!("button:{c}"));
    }
    for key in ["components", "accessory"] {
        match v.get(key) {
            Some(Value::Array(items)) => items.iter().for_each(|i| collect(i, out)),
            Some(item @ Value::Object(_)) => collect(item, out),
            _ => {}
        }
    }
}

#[test]
fn command_while_offline_is_ephemeral() {
    let mut b = bridge(config(&[]), false);
    let a = b.on_command(&cmd("online", None, Kind::Run), Instant::now());
    assert_eq!(
        replies(&a),
        [CommandReply::Ephemeral("Bot is not online.".into())]
    );
}

#[test]
fn commands_outside_command_channels() {
    let mut b = bridge(config(&[]), true);
    let mut c = cmd("online", None, Kind::Run);
    c.guild = None;
    assert_eq!(
        replies(&b.on_command(&c, Instant::now())),
        [CommandReply::Ephemeral("Commands only work in a server.".into())]
    );
    let mut cfg = config(&[]);
    cfg.discord.enable_commands_channels = ["bot".to_owned()].into();
    let mut b = bridge(cfg, true);
    assert_eq!(
        replies(&b.on_command(&cmd("online", None, Kind::Run), Instant::now())),
        [CommandReply::Ephemeral(
            "Commands are not enabled in this channel.".into()
        )]
    );
}

#[test]
fn who_with_name_defers_and_asks_wow() {
    let mut b = bridge(config(&[]), true);
    let t = Instant::now();
    let a = b.on_command(&cmd("who", Some("Faust"), Kind::Run), t);
    assert_eq!(replies(&a), [CommandReply::Defer]);
    assert!(a.contains(&Action::Game(GameCommand::Who { name: "Faust".into() })));
    let answer = b.on_game(&GameEvent::WhoResult(vec![WhoEntry {
        name: "Faust".into(),
        guild: "Forge".into(),
        level: 80,
        class: 3,
        race: 1,
        zone: 1,
    }]));
    let r = replies(&answer);
    assert_eq!(r.len(), 1);
    let CommandReply::Followup(cards) = &r[0] else {
        panic!("{r:?}")
    };
    assert_eq!(card_texts(cards).last().map(String::as_str), Some("-# 🟢 Online"));
}

#[test]
fn unanswered_who_times_out_with_not_found() {
    let mut b = bridge(config(&[]), true);
    let t = Instant::now();
    b.on_command(&cmd("who", Some("Nobody"), Kind::Run), t);
    assert_eq!(b.on_tick(t + Duration::from_secs(5)), Vec::<Action>::new());
    let r = replies(&b.on_tick(t + Duration::from_secs(10)));
    let [CommandReply::Followup(cards)] = r.as_slice() else {
        panic!("{r:?}")
    };
    assert_eq!(
        card_texts(cards),
        ["No player named **Nobody** is currently playing."]
    );
}

#[test]
fn online_replies_with_cards_and_a_refresh_button() {
    let mut b = bridge(config(&[]), true);
    let r = replies(&b.on_command(&cmd("online", None, Kind::Run), Instant::now()));
    let [CommandReply::Defer, CommandReply::Followup(cards)] = r.as_slice() else {
        panic!("{r:?}")
    };
    let texts = card_texts(cards);
    assert_eq!(texts[0], "## <Forge> online");
    assert!(texts.iter().any(|t| t.starts_with("**Abe**")), "{texts:?}");
    assert!(
        texts.iter().all(|t| !t.contains("Botchar")),
        "the bot is left out"
    );
    assert_eq!(
        texts.last().map(String::as_str),
        Some(format!("button:{REFRESH_ONLINE}").as_str())
    );
    let who_alone = replies(&b.on_command(&cmd("who", None, Kind::Run), Instant::now()));
    assert!(matches!(
        who_alone.as_slice(),
        [CommandReply::Defer, CommandReply::Followup(_)]
    ));
    let refresh = replies(&b.on_command(&cmd("online", None, Kind::Refresh), Instant::now()));
    assert!(
        matches!(refresh.as_slice(), [CommandReply::UpdateCards(_)]),
        "{refresh:?}"
    );
}

#[test]
fn gmotd_text_or_none() {
    let mut b = bridge(config(&[]), true);
    let r = replies(&b.on_command(&cmd("gmotd", None, Kind::Run), Instant::now()));
    assert_eq!(
        r,
        [
            CommandReply::Defer,
            CommandReply::FollowupText("Guild Message of the Day: Raid at 8".into())
        ]
    );
    b.on_game(&GameEvent::Guild(Arc::new(snapshot(Some("")))));
    let r = replies(&b.on_command(&cmd("gmotd", None, Kind::Run), Instant::now()));
    assert_eq!(
        r,
        [
            CommandReply::Defer,
            CommandReply::FollowupText("No guild message of the day is set.".into())
        ]
    );
}

#[test]
fn autocomplete_from_roster() {
    let mut b = bridge(config(&[]), true);
    let r = replies(&b.on_command(&cmd("who", Some("FA"), Kind::Autocomplete), Instant::now()));
    assert_eq!(
        r,
        [CommandReply::Choices(vec!["Faust".into(), "Fanny".into()])],
        "online first, then by name"
    );
    let offline =
        bridge(config(&[]), false).on_command(&cmd("who", Some("fa"), Kind::Autocomplete), Instant::now());
    assert_eq!(replies(&offline), [CommandReply::Choices(Vec::new())]);
}

fn who_sent(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Game(GameCommand::Who { name }) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn second_who_waits_for_the_first() {
    let mut b = bridge(config(&[]), true);
    let t = Instant::now();
    assert_eq!(
        who_sent(&b.on_command(&cmd("who", Some("Faust"), Kind::Run), t)),
        ["Faust"]
    );
    let mut second = cmd("who", Some("Abe"), Kind::Run);
    second.token = "tok2".into();
    assert_eq!(who_sent(&b.on_command(&second, t)), Vec::<String>::new());
    let answer = b.on_game(&GameEvent::WhoResult(Vec::new()));
    assert_eq!(who_sent(&answer), ["Abe"]);
    let tokens: Vec<String> = answer
        .iter()
        .filter_map(|a| match a {
            Action::Discord(DiscordCommand::Respond { token, .. }) => Some(token.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(tokens, ["tok"], "the empty answer went to Faust's request");
    let timeout = b.on_tick(t + Duration::from_secs(30));
    assert_eq!(who_sent(&timeout), Vec::<String>::new());
    assert_eq!(replies(&timeout).len(), 1, "Abe times out on its own clock");
}
