use std::collections::HashMap;
use std::io::Write as _;

use wowchat::config::{ChatDirection, ChatType, ConfigError, Expansion, Platform, load};

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |key| map.get(key).cloned()
}

const BASE: &[(&str, &str)] = &[
    ("DISCORD_TOKEN", "t"),
    ("WOW_ACCOUNT", "bot"),
    ("WOW_PASSWORD", "p"),
    ("WOW_CHARACTER", "Botchar"),
    ("WOW_REALMLIST", "logon.example.org"),
    ("WOW_REALM", "Realm"),
];

fn with(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut all = BASE.to_vec();
    all.extend_from_slice(extra);
    all
}

#[test]
fn missing_token_is_an_error() {
    assert!(matches!(load(None, &|_| None), Err(ConfigError::Missing(k)) if k == "discord.token"));
}

#[test]
fn coa_version_connects_as_335() {
    let c = load(None, &env(&with(&[("WOW_VERSION", "coa")]))).unwrap();
    assert!(c.wow.coa);
    assert_eq!(c.wow.version, "3.3.5");
    assert_eq!(c.wow.expansion, Expansion::Wotlk);
    assert_eq!(c.wow.game_build, 12340);
    assert_eq!(c.wow.realm_build, 12340);
}

#[test]
fn default_version_is_vanilla_1121() {
    let c = load(None, &env(BASE)).unwrap();
    assert_eq!(c.wow.version, "1.12.1");
    assert_eq!(c.wow.expansion, Expansion::Vanilla);
    assert_eq!(c.wow.game_build, 5875);
    assert!(!c.wow.coa);
}

#[test]
fn empty_env_value_is_unset() {
    let c = load(
        None,
        &env(&with(&[("WOW_HARDWARE_ID", ""), ("WOW_PLATFORM", "")])),
    )
    .unwrap();
    assert_eq!(c.wow.hardware_id, None);
    assert_eq!(c.wow.platform, Platform::Mac);
}

#[test]
fn hardware_id_and_attestation_are_trimmed_and_unquoted() {
    let c = load(
        None,
        &env(&with(&[
            ("WOW_HARDWARE_ID", " \"off\" "),
            ("WOW_ATTESTATION_BUILD", "/app/attestation"),
        ])),
    )
    .unwrap();
    assert_eq!(c.wow.hardware_id.as_deref(), Some("off"));
    assert_eq!(c.wow.attestation_build.as_deref(), Some("/app/attestation"));
}

#[test]
fn base64_token_wins() {
    let mut pairs = with(&[("DISCORD_TOKEN_BASE64", "dG9rZW4K")]);
    pairs.retain(|(k, _)| *k != "DISCORD_TOKEN");
    pairs.push(("DISCORD_TOKEN", "plain"));
    let c = load(None, &env(&pairs)).unwrap();
    assert_eq!(c.discord.token, "token");
}

#[test]
fn quoted_plain_token_is_unquoted() {
    let mut pairs = with(&[]);
    pairs.retain(|(k, _)| *k != "DISCORD_TOKEN");
    pairs.push(("DISCORD_TOKEN", "\"abc\""));
    assert_eq!(load(None, &env(&pairs)).unwrap().discord.token, "abc");
}

#[test]
fn system_channel_disabled_by_default() {
    let c = load(None, &env(BASE)).unwrap();
    assert!(!c.channels.iter().any(|ch| ch.wow.tp == ChatType::System));
    let c = load(None, &env(&with(&[("SYSTEM_MESSAGES_ENABLED", "1")]))).unwrap();
    let system = c
        .channels
        .iter()
        .find(|ch| ch.wow.tp == ChatType::System)
        .unwrap();
    assert_eq!(system.direction, ChatDirection::WowToDiscord);
    assert_eq!(system.discord.format, "[SYSTEM]: %message");
}

#[test]
fn guild_and_officer_channels_take_env_ids() {
    let c = load(
        None,
        &env(&with(&[
            ("GUILD_CHAT_CHANNEL_ID", "111"),
            ("OFFICER_CHAT_CHANNEL_ID", "222"),
        ])),
    )
    .unwrap();
    let guild = c.channels.iter().find(|ch| ch.wow.tp == ChatType::Guild).unwrap();
    assert_eq!(guild.discord.channel, "111");
    assert_eq!(guild.direction, ChatDirection::Both);
    assert_eq!(guild.wow.format, "[%user]: %message");
    let officer = c
        .channels
        .iter()
        .find(|ch| ch.wow.tp == ChatType::Officer)
        .unwrap();
    assert_eq!(officer.discord.channel, "222");
}

#[test]
fn realmlist_host_port() {
    let c = load(None, &env(&with(&[("WOW_REALMLIST", "logon.x:3725")]))).unwrap();
    assert_eq!(
        (c.wow.realmlist.host.as_str(), c.wow.realmlist.port),
        ("logon.x", 3725)
    );
    let c = load(None, &env(BASE)).unwrap();
    assert_eq!(c.wow.realmlist.port, 3724);
    assert_eq!(c.wow.realmlist.name, "Realm");
}

#[test]
fn account_upper_cased_ascii_only() {
    let c = load(None, &env(&with(&[("WOW_ACCOUNT", "bot_ä1")]))).unwrap();
    assert_eq!(c.wow.account, "BOT_ä1".as_bytes());
}

#[test]
/// Scala's defaults without the surrounding backticks: a code span inside a card looks wrong (spec).
fn notification_defaults_match_scala() {
    let c = load(None, &env(BASE)).unwrap();
    let n = &c.guild.notifications;
    assert!(!n["online"].enabled);
    assert!(n["promoted"].enabled);
    assert_eq!(
        n["removed"].format,
        "[%target] has been kicked out of the guild by [%user]."
    );
    assert!(n["achievement"].enabled);
    let c = load(None, &env(&with(&[("ACHIEVEMENT_ANNOUNCEMENTS_ENABLED", "0")]))).unwrap();
    assert!(!c.guild.notifications["achievement"].enabled);
}

#[test]
fn guild_extras_defaults() {
    let c = load(
        None,
        &env(&with(&[
            ("GUILD_WELCOME_MESSAGE_ENABLED", "1"),
            ("GUILD_WELCOME_MESSAGE_MIN_LEVEL", "20"),
        ])),
    )
    .unwrap();
    let w = c.guild.welcome_message.as_ref().unwrap();
    assert!(w.enabled);
    assert_eq!(w.min_level, 20);
    assert_eq!(
        w.message,
        "Welcome to the guild, %user! We're glad to have you join us."
    );
    let r = c.guild.role_sync.as_ref().unwrap();
    assert!(!r.enabled);
    assert_eq!(r.pattern, r"(?:^|(?<=\s))@?([a-zA-Z0-9_.]{2,80})(?=$|\s)");
    assert!(!c.guild.hourly_announcement.as_ref().unwrap().enabled);
}

#[test]
fn new_discord_options_default_on() {
    let c = load(None, &env(BASE)).unwrap();
    assert!(c.discord.enable_details_reports);
    assert!(c.discord.webhook_relay);
    assert_eq!(
        c.discord.class_icon_base_url,
        "https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/"
    );
    assert!(!c.discord.enable_dot_commands);
    assert!(c.discord.enable_tag_failed_notifications);
    let c = load(
        None,
        &env(&with(&[
            ("DETAILS_REPORTS_ENABLED", "0"),
            ("DISCORD_WEBHOOK_RELAY", "false"),
        ])),
    )
    .unwrap();
    assert!(!c.discord.enable_details_reports);
    assert!(!c.discord.webhook_relay);
}

#[test]
fn link_urls_drop_empty_entries() {
    let c = load(
        None,
        &env(&with(&[
            ("LINK_URL_ITEM", "https://x/items/{id}"),
            ("LINK_URL_SPELL", ""),
        ])),
    )
    .unwrap();
    assert_eq!(
        c.discord.link_urls.get("item").map(String::as_str),
        Some("https://x/items/{id}")
    );
    assert!(!c.discord.link_urls.contains_key("spell"));
}

#[test]
fn default_filters_are_enabled_with_two_patterns() {
    let f = load(None, &env(BASE)).unwrap().filters.unwrap();
    assert!(f.enabled);
    assert_eq!(f.patterns.len(), 2);
}

#[test]
fn user_file_overrides_defaults_and_env_overrides_file() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(
        file,
        "[wow]\nversion = \"2.4.3\"\nlocale = \"deDE\"\n[discord]\nenable_dot_commands = true"
    )
    .unwrap();
    let c = load(Some(file.path()), &env(&with(&[("WOW_VERSION", "3.3.5")]))).unwrap();
    assert_eq!(c.wow.locale, "deDE");
    assert_eq!(c.wow.version, "3.3.5");
    assert!(c.discord.enable_dot_commands);
}

/// Scala applied these variables only where its conf named them; a user's own channel list stands.
#[test]
fn user_channel_list_is_not_rewritten_by_channel_env_vars() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(
        file,
        "[[chat.channels]]\ndirection = \"both\"\nwow = {{ type = \"Officer\", format = \"%message\" }}\ndiscord = {{ channel = \"officers\", format = \"%message\" }}\n\
         [[chat.channels]]\ndirection = \"both\"\nwow = {{ type = \"Guild\", format = \"%message\" }}\ndiscord = {{ channel = \"guildies\", format = \"%message\" }}\n\
         [[chat.channels]]\ndirection = \"both\"\nwow = {{ type = \"Channel\", channel = \"world\", format = \"%message\" }}\ndiscord = {{ channel = \"world\", format = \"%message\" }}"
    )
    .unwrap();
    let vars = with(&[
        ("GUILD_CHAT_CHANNEL_ID", "public"),
        ("OFFICER_CHAT_CHANNEL_ID", "secret"),
        ("SYSTEM_MESSAGES_ENABLED", "0"),
    ]);
    let c = load(Some(file.path()), &env(&vars)).unwrap();
    let channels: Vec<&str> = c.channels.iter().map(|ch| ch.discord.channel.as_str()).collect();
    assert_eq!(channels, ["officers", "guildies", "world"]);
}

#[test]
fn unknown_key_in_user_file_is_an_error() {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    writeln!(file, "[wow]\nrealmlistt = \"typo\"").unwrap();
    assert!(
        matches!(load(Some(file.path()), &env(BASE)), Err(ConfigError::UnknownKey(k)) if k == "wow.realmlistt")
    );
}

#[test]
fn unsupported_version_is_an_error() {
    assert!(matches!(
        load(None, &env(&with(&[("WOW_VERSION", "9.9.9")]))),
        Err(ConfigError::Invalid(_))
    ));
}

#[test]
fn env_file_reads_docker_style_values() {
    let text = "# comment\nWOW_REALM=Pale Reach\n\nGUILD_WELCOME_MESSAGE=\"Hi %user, = welcome\"\nEMPTY=\nexport WOW_ACCOUNT='bot'\nnot a pair\r\nWOW_VERSION=coa\r\n";
    assert_eq!(
        wowchat::config::parse_env_file(text),
        vec![
            ("WOW_REALM".to_owned(), "Pale Reach".to_owned()),
            (
                "GUILD_WELCOME_MESSAGE".to_owned(),
                "Hi %user, = welcome".to_owned()
            ),
            ("EMPTY".to_owned(), String::new()),
            ("WOW_ACCOUNT".to_owned(), "bot".to_owned()),
            ("WOW_VERSION".to_owned(), "coa".to_owned()),
        ]
    );
}

#[test]
fn quoted_env_values_lose_their_quotes() {
    let c = load(
        None,
        &env(&with(&[
            ("WOW_REALM", "\"Pale Reach\""),
            ("WOW_CHARACTER", "'Baesic'"),
        ])),
    )
    .unwrap();
    assert_eq!(c.wow.realmlist.name, "Pale Reach");
    assert_eq!(c.wow.character, "Baesic");
}
