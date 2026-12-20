//! Environment variable → config key table. Names and meanings are the Scala bot's.

/// `(variable, dotted key)`; a numeric segment indexes into an array.
pub const ENV_MAP: &[(&str, &str)] = &[
    ("DISCORD_TOKEN", "discord.token"),
    ("DISCORD_TOKEN_BASE64", "discord.token_base64"),
    ("ITEM_DATABASE", "discord.item_database"),
    ("LINK_URL_ITEM", "discord.link_urls.item"),
    ("LINK_URL_SPELL", "discord.link_urls.spell"),
    ("LINK_URL_QUEST", "discord.link_urls.quest"),
    ("LINK_URL_ACHIEVEMENT", "discord.link_urls.achievement"),
    ("DETAILS_REPORTS_ENABLED", "discord.enable_details_reports"),
    ("DISCORD_WEBHOOK_RELAY", "discord.webhook_relay"),
    ("CLASS_ICON_BASE_URL", "discord.class_icon_base_url"),
    ("WOW_PLATFORM", "wow.platform"),
    ("WOW_VERSION", "wow.version"),
    ("WOW_REALMLIST", "wow.realmlist"),
    ("WOW_REALM", "wow.realm"),
    ("WOW_ACCOUNT", "wow.account"),
    ("WOW_PASSWORD", "wow.password"),
    ("WOW_CHARACTER", "wow.character"),
    ("WOW_HARDWARE_ID", "wow.hardware_id"),
    ("WOW_ATTESTATION_BUILD", "wow.attestation_build"),
    ("ACHIEVEMENT_ANNOUNCEMENTS_ENABLED", "guild.achievement.enabled"),
    ("GUILD_WELCOME_MESSAGE_ENABLED", "guild.welcome_message.enabled"),
    ("GUILD_WELCOME_MESSAGE", "guild.welcome_message.message"),
    (
        "GUILD_WELCOME_MESSAGE_MIN_LEVEL",
        "guild.welcome_message.min_level",
    ),
    ("GUILD_ROLE_SYNC_ENABLED", "guild.role_sync.enabled"),
    ("GUILD_ROLE_ID", "guild.role_sync.role_id"),
    (
        "GUILD_HOURLY_ANNOUNCEMENT_ENABLED",
        "guild.hourly_announcement.enabled",
    ),
    (
        "GUILD_HOURLY_ANNOUNCEMENT_MESSAGE",
        "guild.hourly_announcement.message",
    ),
    ("GUILD_CHAT_CHANNEL_ID", "chat.channels.0.discord.channel"),
    ("OFFICER_CHAT_CHANNEL_ID", "chat.channels.1.discord.channel"),
    ("GUILD_CHAT_CHANNEL_ID", "chat.channels.2.discord.channel"),
    ("SYSTEM_MESSAGES_ENABLED", "chat.channels.2.enabled"),
];

/// Reads a docker-compose `env_file` (the format Coolify uses): `KEY=VALUE` lines, value taken
/// verbatim to the end of the line, one pair of surrounding quotes removed, `#` lines ignored.
#[must_use]
pub fn parse_env_file(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let l = l.strip_prefix("export ").unwrap_or(l);
            let (key, value) = l.split_once('=')?;
            let value = value.trim();
            let unquoted = ['"', '\'']
                .iter()
                .find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q))
                .unwrap_or(value);
            Some((key.trim().to_owned(), unquoted.to_owned()))
        })
        .collect()
}
