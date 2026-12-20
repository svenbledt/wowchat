//! Configuration: built-in defaults, an optional user TOML file, then environment variables.

mod env;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use base64::Engine as _;
use toml::{Table, Value};

pub use env::{ENV_MAP, parse_env_file};

const DEFAULTS: &str = include_str!("defaults.toml");

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required setting `{0}`")]
    Missing(String),
    #[error("invalid setting: {0}")]
    Invalid(String),
    #[error("unknown setting `{0}` in the config file")]
    UnknownKey(String),
    #[error("config file could not be parsed: {0}")]
    Parse(String),
    #[error("config file could not be read: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub discord: DiscordConfig,
    pub wow: WowConfig,
    pub guild: GuildConfig,
    pub channels: Vec<ChannelConfig>,
    pub filters: Option<FiltersConfig>,
}

#[derive(Debug, Clone)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per env switch")]
pub struct DiscordConfig {
    pub token: String,
    pub enable_dot_commands: bool,
    pub dot_commands_whitelist: HashSet<String>,
    pub enable_commands_channels: HashSet<String>,
    pub enable_tag_failed_notifications: bool,
    pub item_database: Option<String>,
    pub link_urls: HashMap<String, String>,
    pub enable_details_reports: bool,
    pub webhook_relay: bool,
    pub class_icon_base_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expansion {
    Vanilla,
    Tbc,
    Wotlk,
    Cataclysm,
    Mop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
}

#[derive(Debug, Clone)]
pub struct RealmListConfig {
    pub name: String,
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub struct WowConfig {
    pub locale: String,
    pub platform: Platform,
    /// "3.3.5" for Conquest of Azeroth; `coa` tells the two apart.
    pub version: String,
    pub expansion: Expansion,
    pub coa: bool,
    pub realm_build: u16,
    pub game_build: u16,
    pub realmlist: RealmListConfig,
    /// Upper-cased (ASCII letters only) UTF-8 bytes, as the servers expect.
    pub account: Vec<u8>,
    pub password: String,
    pub character: String,
    pub enable_server_motd: bool,
    pub hardware_id: Option<String>,
    pub attestation_build: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GuildNotificationConfig {
    pub enabled: bool,
    pub format: String,
    pub channel: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RoleSyncConfig {
    pub enabled: bool,
    pub role_id: Option<String>,
    pub pattern: String,
}

#[derive(Debug, Clone)]
pub struct WelcomeMessageConfig {
    pub enabled: bool,
    pub message: String,
    pub min_level: u32,
}

#[derive(Debug, Clone)]
pub struct HourlyAnnouncementConfig {
    pub enabled: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct GuildConfig {
    pub notifications: BTreeMap<String, GuildNotificationConfig>,
    pub role_sync: Option<RoleSyncConfig>,
    pub welcome_message: Option<WelcomeMessageConfig>,
    pub hourly_announcement: Option<HourlyAnnouncementConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatDirection {
    Both,
    WowToDiscord,
    DiscordToWow,
}

/// Chat type as named in the config; the byte value depends on the expansion (see `game`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatType {
    System,
    Say,
    Guild,
    Officer,
    Yell,
    Emote,
    Whisper,
    Channel,
}

#[derive(Debug, Clone)]
pub struct FiltersConfig {
    pub enabled: bool,
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct WowChannelConfig {
    pub id: Option<i32>,
    pub tp: ChatType,
    pub channel: Option<String>,
    pub format: String,
    pub filters: Option<FiltersConfig>,
}

#[derive(Debug, Clone)]
pub struct DiscordChannelConfig {
    pub channel: String,
    pub format: String,
    pub filters: Option<FiltersConfig>,
}

#[derive(Debug, Clone)]
pub struct ChannelConfig {
    pub direction: ChatDirection,
    pub wow: WowChannelConfig,
    pub discord: DiscordChannelConfig,
}

pub const NOTIFICATION_KEYS: [&str; 9] = [
    "online",
    "offline",
    "promoted",
    "demoted",
    "joined",
    "left",
    "removed",
    "motd",
    "achievement",
];

/// Loads the configuration. `env` looks up an environment variable; an empty value counts as unset.
pub fn load(file: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Result<Config, ConfigError> {
    let mut root: Table = DEFAULTS
        .parse()
        .map_err(|e: toml::de::Error| ConfigError::Parse(e.to_string()))?;
    let mut own_channels = false;
    if let Some(path) = file {
        let user: Table = std::fs::read_to_string(path)?
            .parse()
            .map_err(|e: toml::de::Error| ConfigError::Parse(e.to_string()))?;
        check_known(&user, "")?;
        own_channels = table_at(&user, "chat").is_some_and(|chat| chat.contains_key("channels"));
        merge(&mut root, user);
    }
    for (var, key) in ENV_MAP {
        if own_channels && key.starts_with("chat.channels.") {
            continue;
        }
        if let Some(value) = env(var).map(|v| strip_quotes(&v)).filter(|v| !v.is_empty()) {
            set_path(&mut root, key, Value::String(value));
        }
    }
    build(&root)
}

fn build(root: &Table) -> Result<Config, ConfigError> {
    let discord = build_discord(root)?;
    let wow = build_wow(root)?;
    Ok(Config {
        discord,
        wow,
        guild: build_guild(root),
        channels: build_channels(root)?,
        filters: table_at(root, "filters").map(build_filters),
    })
}

fn build_discord(root: &Table) -> Result<DiscordConfig, ConfigError> {
    let d = table_at(root, "discord").cloned().unwrap_or_default();
    Ok(DiscordConfig {
        token: resolve_token(opt_str(&d, "token_base64"), opt_str(&d, "token"))?,
        enable_dot_commands: bool_or(&d, "enable_dot_commands", true),
        dot_commands_whitelist: str_list(&d, "dot_commands_whitelist")
            .map(|s| s.to_lowercase())
            .collect(),
        enable_commands_channels: str_list(&d, "enable_commands_channels")
            .map(|s| s.to_lowercase())
            .collect(),
        enable_tag_failed_notifications: bool_or(&d, "enable_tag_failed_notifications", true),
        item_database: opt_str(&d, "item_database")
            .map(|s| strip_quotes(&s))
            .filter(|s| !s.is_empty()),
        link_urls: table_at(&d, "link_urls")
            .map(|t| {
                ["item", "spell", "quest", "achievement"]
                    .into_iter()
                    .filter_map(|k| {
                        let url = strip_quotes(&opt_str(t, k)?);
                        (!url.is_empty()).then(|| (k.to_owned(), url))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        enable_details_reports: bool_or(&d, "enable_details_reports", true),
        webhook_relay: bool_or(&d, "webhook_relay", true),
        class_icon_base_url: opt_str(&d, "class_icon_base_url").unwrap_or_default(),
    })
}

fn build_wow(root: &Table) -> Result<WowConfig, ConfigError> {
    let w = table_at(root, "wow").cloned().unwrap_or_default();
    let configured = strip_quotes(&opt_str(&w, "version").unwrap_or_else(|| "1.12.1".to_owned()));
    let coa = configured.eq_ignore_ascii_case("coa");
    let version = if coa { "3.3.5".to_owned() } else { configured };
    let expansion = expansion_of(&version)?;
    let build_from_version = build_of(&version)?;
    let build_override = opt_u16(&w, "build")?;
    let realmlist = required(&w, "wow.realmlist")?;
    let (host, port) = match realmlist.split_once(':') {
        Some((host, port)) => (
            host.to_owned(),
            port.trim()
                .parse()
                .map_err(|_| ConfigError::Invalid(format!("wow.realmlist port `{port}`")))?,
        ),
        None => (realmlist.clone(), 3724),
    };
    Ok(WowConfig {
        locale: opt_str(&w, "locale").unwrap_or_else(|| "enUS".to_owned()),
        platform: match opt_str(&w, "platform")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "win" | "windows" => Platform::Windows,
            _ => Platform::Mac,
        },
        version,
        expansion,
        coa,
        realm_build: opt_u16(&w, "realm_build")?
            .or(build_override)
            .unwrap_or(build_from_version),
        game_build: opt_u16(&w, "game_build")?
            .or(build_override)
            .unwrap_or(build_from_version),
        realmlist: RealmListConfig {
            name: required(&w, "wow.realm")?,
            host,
            port,
        },
        account: upper_ascii(&required(&w, "wow.account")?).into_bytes(),
        password: required(&w, "wow.password")?,
        character: required(&w, "wow.character")?,
        enable_server_motd: bool_or(&w, "enable_server_motd", true),
        hardware_id: opt_str(&w, "hardware_id")
            .map(|s| strip_quotes(&s))
            .filter(|s| !s.is_empty()),
        attestation_build: opt_str(&w, "attestation_build")
            .map(|s| strip_quotes(&s))
            .filter(|s| !s.is_empty()),
    })
}

fn build_guild(root: &Table) -> GuildConfig {
    let g = table_at(root, "guild").cloned().unwrap_or_default();
    let notifications = NOTIFICATION_KEYS
        .iter()
        .map(|key| {
            let t = table_at(&g, key).cloned().unwrap_or_default();
            let config = GuildNotificationConfig {
                enabled: bool_or(&t, "enabled", false),
                format: opt_str(&t, "format").unwrap_or_default(),
                channel: opt_str(&t, "channel").filter(|s| !s.is_empty()),
            };
            ((*key).to_owned(), config)
        })
        .collect();
    GuildConfig {
        notifications,
        role_sync: table_at(&g, "role_sync").map(|t| RoleSyncConfig {
            enabled: bool_or(t, "enabled", false),
            role_id: opt_str(t, "role_id").filter(|s| !s.is_empty()),
            pattern: opt_str(t, "pattern").unwrap_or_default(),
        }),
        welcome_message: table_at(&g, "welcome_message").map(|t| WelcomeMessageConfig {
            enabled: bool_or(t, "enabled", false),
            message: opt_str(t, "message").unwrap_or_default(),
            min_level: opt_int(t, "min_level")
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(10),
        }),
        hourly_announcement: table_at(&g, "hourly_announcement").map(|t| HourlyAnnouncementConfig {
            enabled: bool_or(t, "enabled", false),
            message: opt_str(t, "message").unwrap_or_default(),
        }),
    }
}

fn build_channels(root: &Table) -> Result<Vec<ChannelConfig>, ConfigError> {
    let Some(Value::Array(channels)) = table_at(root, "chat").and_then(|c| c.get("channels")) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (i, entry) in channels.iter().enumerate() {
        let Value::Table(c) = entry else {
            return Err(ConfigError::Invalid(format!("chat.channels.{i} is not a table")));
        };
        if !bool_or(c, "enabled", true) {
            continue;
        }
        let wow = table_at(c, "wow").cloned().unwrap_or_default();
        let discord = table_at(c, "discord").cloned().unwrap_or_default();
        let direction = match opt_str(c, "direction").as_deref() {
            Some("both") => ChatDirection::Both,
            Some("wow_to_discord") => ChatDirection::WowToDiscord,
            Some("discord_to_wow") => ChatDirection::DiscordToWow,
            other => {
                return Err(ConfigError::Invalid(format!(
                    "chat.channels.{i}.direction `{other:?}`"
                )));
            }
        };
        out.push(ChannelConfig {
            direction,
            wow: WowChannelConfig {
                id: opt_int(&wow, "id").and_then(|v| i32::try_from(v).ok()),
                tp: parse_chat_type(&opt_str(&wow, "type").unwrap_or_default())
                    .ok_or_else(|| ConfigError::Invalid(format!("chat.channels.{i}.wow.type")))?,
                channel: opt_str(&wow, "channel").filter(|s| !s.is_empty()),
                format: opt_str(&wow, "format").unwrap_or_default(),
                filters: table_at(&wow, "filters").map(build_filters),
            },
            discord: DiscordChannelConfig {
                channel: opt_str(&discord, "channel").unwrap_or_default(),
                format: opt_str(&discord, "format")
                    .ok_or_else(|| ConfigError::Missing(format!("chat.channels.{i}.discord.format")))?,
                filters: table_at(&discord, "filters").map(build_filters),
            },
        });
    }
    Ok(out)
}

fn build_filters(t: &Table) -> FiltersConfig {
    FiltersConfig {
        enabled: bool_or(t, "enabled", false),
        patterns: str_list(t, "patterns").collect(),
    }
}

fn parse_chat_type(tp: &str) -> Option<ChatType> {
    Some(match tp.to_lowercase().as_str() {
        "system" => ChatType::System,
        "say" => ChatType::Say,
        "guild" => ChatType::Guild,
        "officer" => ChatType::Officer,
        "yell" => ChatType::Yell,
        "emote" => ChatType::Emote,
        "whisper" => ChatType::Whisper,
        "channel" | "custom" => ChatType::Channel,
        _ => return None,
    })
}

fn expansion_of(version: &str) -> Result<Expansion, ConfigError> {
    Ok(match version {
        v if v.starts_with("1.") => Expansion::Vanilla,
        v if v.starts_with("2.") => Expansion::Tbc,
        v if v.starts_with("3.") => Expansion::Wotlk,
        "4.3.4" => Expansion::Cataclysm,
        "5.4.8" => Expansion::Mop,
        v => return Err(ConfigError::Invalid(format!("version {v} not supported"))),
    })
}

fn build_of(version: &str) -> Result<u16, ConfigError> {
    Ok(match version {
        "1.6.1" => 4544,
        "1.6.2" => 4565,
        "1.6.3" => 4620,
        "1.7.1" => 4695,
        "1.8.4" => 4878,
        "1.9.4" => 5086,
        "1.10.2" => 5302,
        "1.11.2" => 5464,
        "1.12.1" => 5875,
        "1.12.2" => 6005,
        "1.12.3" => 6141,
        "2.4.3" => 8606,
        "3.2.2" => 10505,
        "3.3.0" => 11159,
        "3.3.2" => 11403,
        "3.3.3" => 11723,
        "3.3.5" => 12340,
        "4.3.4" => 15595,
        "5.4.8" => 18414,
        v => return Err(ConfigError::Invalid(format!("build {v} not supported"))),
    })
}

fn resolve_token(base64: Option<String>, plain: Option<String>) -> Result<String, ConfigError> {
    let token = match base64.map(|s| strip_quotes(&s)).filter(|s| !s.is_empty()) {
        Some(encoded) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&encoded)
                .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&encoded))
                .map_err(|e| {
                    ConfigError::Invalid(format!("DISCORD_TOKEN_BASE64 is not valid base64: {e}"))
                })?;
            strip_quotes(&String::from_utf8_lossy(&bytes))
        }
        None => plain.map(|s| strip_quotes(&s)).unwrap_or_default(),
    };
    if token.is_empty() {
        return Err(ConfigError::Missing("discord.token".to_owned()));
    }
    Ok(token)
}

/// Trims white space and surrounding quotes (e.g. `DISCORD_TOKEN="abc"` passed through literally).
fn strip_quotes(raw: &str) -> String {
    let mut value = raw.trim();
    while value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        value = value[1..value.len() - 1].trim();
    }
    value.to_owned()
}

fn upper_ascii(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_uppercase()).collect()
}

fn table_at<'a>(t: &'a Table, key: &str) -> Option<&'a Table> {
    t.get(key).and_then(Value::as_table)
}

fn opt_str(t: &Table, key: &str) -> Option<String> {
    match t.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Integer(i) => Some(i.to_string()),
        Value::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn required(t: &Table, dotted: &str) -> Result<String, ConfigError> {
    let key = dotted.rsplit('.').next().unwrap_or(dotted);
    opt_str(t, key)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ConfigError::Missing(dotted.to_owned()))
}

/// Scala's rule: `true`, `1`, `y`, `yes` (any case) are true, any other text is false.
fn bool_or(t: &Table, key: &str, default: bool) -> bool {
    match t.get(key) {
        Some(Value::Boolean(b)) => *b,
        Some(Value::Integer(i)) => *i == 1,
        Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "true" | "1" | "y" | "yes"),
        _ => default,
    }
}

fn opt_int(t: &Table, key: &str) -> Option<i64> {
    match t.get(key)? {
        Value::Integer(i) => Some(*i),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn opt_u16(t: &Table, key: &str) -> Result<Option<u16>, ConfigError> {
    opt_int(t, key)
        .map(|v| u16::try_from(v).map_err(|_| ConfigError::Invalid(format!("wow.{key} `{v}`"))))
        .transpose()
}

fn str_list<'a>(t: &'a Table, key: &str) -> impl Iterator<Item = String> + 'a {
    t.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
}

fn merge(base: &mut Table, over: Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(Value::Table(b)), Value::Table(o)) => merge(b, o),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// Sets a dotted key, creating tables on the way. A numeric segment indexes into an existing
/// array; when the array is shorter (the user file replaced it), the value is dropped.
fn set_path(root: &mut Table, dotted: &str, value: Value) {
    let mut parts = dotted.split('.').peekable();
    let mut current = root;
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            current.insert(part.to_owned(), value);
            return;
        }
        let next = current
            .entry(part.to_owned())
            .or_insert_with(|| Value::Table(Table::new()));
        current = match next {
            Value::Table(t) => t,
            Value::Array(items) => {
                let Some(index) = parts.next().and_then(|p| p.parse::<usize>().ok()) else {
                    return;
                };
                match items.get_mut(index) {
                    Some(Value::Table(t)) if parts.peek().is_some() => t,
                    _ => return,
                }
            }
            _ => return,
        };
    }
}

const KNOWN: &[&str] = &[
    "discord.token",
    "discord.token_base64",
    "discord.enable_dot_commands",
    "discord.dot_commands_whitelist",
    "discord.enable_commands_channels",
    "discord.enable_tag_failed_notifications",
    "discord.item_database",
    "discord.link_urls.item",
    "discord.link_urls.spell",
    "discord.link_urls.quest",
    "discord.link_urls.achievement",
    "discord.enable_details_reports",
    "discord.webhook_relay",
    "discord.class_icon_base_url",
    "wow.platform",
    "wow.locale",
    "wow.enable_server_motd",
    "wow.version",
    "wow.build",
    "wow.realm_build",
    "wow.game_build",
    "wow.realmlist",
    "wow.realm",
    "wow.account",
    "wow.password",
    "wow.character",
    "wow.hardware_id",
    "wow.attestation_build",
    "guild.welcome_message.enabled",
    "guild.welcome_message.message",
    "guild.welcome_message.min_level",
    "guild.role_sync.enabled",
    "guild.role_sync.role_id",
    "guild.role_sync.pattern",
    "guild.hourly_announcement.enabled",
    "guild.hourly_announcement.message",
    "chat.channels[].enabled",
    "chat.channels[].direction",
    "chat.channels[].wow.type",
    "chat.channels[].wow.format",
    "chat.channels[].wow.channel",
    "chat.channels[].wow.id",
    "chat.channels[].wow.filters.enabled",
    "chat.channels[].wow.filters.patterns",
    "chat.channels[].discord.channel",
    "chat.channels[].discord.format",
    "chat.channels[].discord.filters.enabled",
    "chat.channels[].discord.filters.patterns",
    "filters.enabled",
    "filters.patterns",
];

fn is_known(pattern: &str) -> bool {
    if let Some(rest) = pattern.strip_prefix("guild.")
        && let Some((event, field)) = rest.split_once('.')
        && NOTIFICATION_KEYS.contains(&event)
    {
        return matches!(field, "enabled" | "format" | "channel");
    }
    KNOWN.contains(&pattern)
}

fn check_known(t: &Table, prefix: &str) -> Result<(), ConfigError> {
    check_table(t, prefix, prefix)
}

/// `shown` is the path reported to the user (with array indices), `pattern` the one matched
/// against `KNOWN` (array entries as `[]`).
fn check_table(t: &Table, shown: &str, pattern: &str) -> Result<(), ConfigError> {
    for (key, value) in t {
        let join = |p: &str| {
            if p.is_empty() {
                key.clone()
            } else {
                format!("{p}.{key}")
            }
        };
        let (shown_key, pattern_key) = (join(shown), join(pattern));
        match value {
            Value::Table(inner) => check_table(inner, &shown_key, &pattern_key)?,
            Value::Array(items) if pattern_key == "chat.channels" => {
                for (i, item) in items.iter().enumerate() {
                    let Value::Table(inner) = item else {
                        return Err(ConfigError::Invalid(format!("{shown_key}.{i} is not a table")));
                    };
                    check_table(inner, &format!("{shown_key}.{i}"), "chat.channels[]")?;
                }
            }
            _ if is_known(&pattern_key) => {}
            _ => return Err(ConfigError::UnknownKey(shown_key)),
        }
    }
    Ok(())
}
