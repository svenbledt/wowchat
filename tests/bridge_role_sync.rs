use std::collections::HashMap;
use std::sync::Arc;

use wowchat::bridge::role_sync::{self, RolePlan};
use wowchat::bridge::{Action, Bridge};
use wowchat::config::{Config, load};
use wowchat::discord::{Directory, DiscordCommand, Names, RoleMembers};
use wowchat::game::GameEvent;
use wowchat::game::guild::{GuildMember, GuildSnapshot};

const PATTERN: &str = r"(?:^|(?<=\s))@?([a-zA-Z0-9_.]{2,80})(?=$|\s)";

fn member(name: &str, online: bool, note: &str) -> GuildMember {
    GuildMember {
        name: name.into(),
        online,
        class: 1,
        level: 80,
        zone: 1,
        last_logoff_days: 0.0,
        public_note: String::new(),
        officer_note: note.into(),
    }
}

fn snapshot(members: &[(&str, bool, &str)]) -> GuildSnapshot {
    let mut s = GuildSnapshot {
        name: "Forge".into(),
        ..GuildSnapshot::default()
    };
    for (i, (n, o, note)) in members.iter().enumerate() {
        s.members.insert(i as u64, member(n, *o, note));
    }
    s
}

fn pattern() -> fancy_regex::Regex {
    match fancy_regex::Regex::new(PATTERN) {
        Ok(r) => r,
        Err(e) => panic!("{e}"),
    }
}

fn discord_members() -> Vec<(u64, String, bool)> {
    vec![
        (1, "sven".into(), false),
        (2, "other".into(), true),
        (3, "stale".into(), true),
    ]
}

#[test]
fn role_sync_plan_is_minimal() {
    let roster = snapshot(&[
        ("Faust", true, "@sven sven other"),
        ("Abe", false, "sven"),
        ("Cid", false, "other"),
    ]);
    let plan = role_sync::plan(&roster, &discord_members(), &pattern());
    assert_eq!(
        plan,
        RolePlan {
            add: vec![(1, "sven".into(), "Faust".into())],
            remove: vec![(3, "stale".into())]
        }
    );
    let first_only = role_sync::plan(
        &snapshot(&[("Faust", true, "sven other")]),
        &discord_members(),
        &pattern(),
    );
    assert_eq!(
        first_only.remove,
        vec![(2, "other".into()), (3, "stale".into())],
        "Scala keeps only the first user a note names"
    );
}

#[test]
fn role_sync_matches_usernames_only() {
    let roster = snapshot(&[("Faust", true, "main: @SVEN, alt"), ("Abe", false, "@Other")]);
    let plan = role_sync::plan(&roster, &discord_members(), &pattern());
    assert_eq!(
        plan.add,
        Vec::<(u64, String, String)>::new(),
        "`@SVEN,` is not a whole word"
    );
    assert_eq!(
        plan.remove,
        vec![(3, "stale".into())],
        "@Other matched case-insensitively and keeps its role"
    );
}

struct Dir;

impl Directory for Dir {
    fn text_channels(&self) -> Vec<(u64, String)> {
        Vec::new()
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
    fn guilds(&self) -> Vec<(u64, String)> {
        vec![(100, "Main".into()), (200, "Other".into())]
    }
    fn role_members(&self, guild: u64, _role: u64) -> Option<RoleMembers> {
        (guild == 100).then(|| RoleMembers {
            role_name: "Raider".into(),
            members: discord_members(),
        })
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

fn guild_actions(cfg: Config, roster: GuildSnapshot) -> Vec<Action> {
    let mut b = Bridge::new(Arc::new(cfg));
    let dir: Arc<dyn Directory> = Arc::new(Dir);
    b.on_ready(dir);
    b.on_game(&GameEvent::Guild(Arc::new(roster)))
}

fn roles(actions: &[Action]) -> Vec<DiscordCommand> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Discord(c @ (DiscordCommand::AddRole { .. } | DiscordCommand::RemoveRole { .. })) => {
                Some(c.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn missing_role_skips_that_server() {
    let cfg = config(&[("GUILD_ROLE_SYNC_ENABLED", "1"), ("GUILD_ROLE_ID", "7")]);
    let a = roles(&guild_actions(
        cfg,
        snapshot(&[("Faust", true, "sven"), ("Cid", false, "other")]),
    ));
    assert_eq!(
        a,
        [
            DiscordCommand::AddRole {
                guild_id: 100,
                user_id: 1,
                role_id: 7,
                role_name: "Raider".into(),
                user_name: "sven".into(),
                character: "Faust".into(),
            },
            DiscordCommand::RemoveRole {
                guild_id: 100,
                user_id: 3,
                role_id: 7,
                role_name: "Raider".into(),
                user_name: "stale".into(),
            },
        ]
    );
    assert_eq!(
        role_sync::missing_role_warning(7, "Other"),
        "Role with ID 7 not found in Discord guild Other"
    );
}

#[test]
fn role_sync_disabled_or_no_role_id() {
    let roster = || snapshot(&[("Faust", true, "sven")]);
    assert_eq!(roles(&guild_actions(config(&[]), roster())), []);
    assert_eq!(
        roles(&guild_actions(
            config(&[("GUILD_ROLE_SYNC_ENABLED", "1")]),
            roster()
        )),
        []
    );
    assert_eq!(
        roles(&guild_actions(config(&[("GUILD_ROLE_ID", "7")]), roster())),
        []
    );
}

fn presence(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Discord(DiscordCommand::Presence(p)) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn presence_counts_other_online_members() {
    let p = |m: &[(&str, bool, &str)]| presence(&guild_actions(config(&[]), snapshot(m)));
    assert_eq!(
        p(&[
            ("Botchar", true, ""),
            ("A", true, ""),
            ("B", true, ""),
            ("C", false, "")
        ]),
        ["2 guildies online"]
    );
    assert_eq!(p(&[("botchar", true, ""), ("A", true, "")]), ["1 guildie online"]);
    assert_eq!(p(&[("Botchar", true, "")]), ["0 guildies online"]);
    assert_eq!(p(&[]), ["0 guildies online"], "never negative");
}

#[test]
fn role_change_is_not_repeated_while_discord_catches_up() {
    let cfg = config(&[("GUILD_ROLE_SYNC_ENABLED", "1"), ("GUILD_ROLE_ID", "7")]);
    let mut b = Bridge::new(Arc::new(cfg));
    let dir: Arc<dyn Directory> = Arc::new(Dir);
    b.on_ready(dir);
    let roster = Arc::new(snapshot(&[("Faust", true, "sven"), ("Cid", false, "other")]));
    assert_eq!(roles(&b.on_game(&GameEvent::Guild(Arc::clone(&roster)))).len(), 2);
    assert_eq!(
        roles(&b.on_game(&GameEvent::Guild(roster))),
        [],
        "the cache still shows the old roles; the changes are already on their way"
    );
}
