WoWChat
=======

WoWChat bridges Discord and a World of Warcraft realm. A bot character logs into the realm and relays
guild, officer and custom-channel chat both ways, posts guild events, and answers who/online
questions. It is clientless: no WoW client runs, only one small program (a static Rust binary).

**It does NOT support WoW Classic or Retail servers.**

## Supported versions

| `WOW_VERSION` | Expansion | Status |
|---|---|---|
| `coa` | Conquest of Azeroth (3.3.5a client with extras) | live-verified, runs in production |
| `3.3.5` | Wrath of the Lich King 3.3.5a | verified through CoA, which uses the same protocol |
| `1.12.1` (also 1.12.2, 1.12.3) | Vanilla | fixtures only |
| `2.4.3` | The Burning Crusade | fixtures only |
| `4.3.4` | Cataclysm (build 15595) | fixtures only |
| `5.4.8` | Mists of Pandaria (build 18414) | fixtures only |

"Fixtures only" means every packet is checked byte for byte against the previous (Scala) WoWChat,
which supported these versions, but this bot has not been run against a real realm of that
version yet. Please open an issue if something goes wrong there.

Some servers change the protocol. For those, see the dedicated forks:
[Ascension](https://github.com/Szyler/AscensionChat), [Turtle WoW](https://github.com/Zebouski/WoWChat-Turtle).

##### Do NOT use this bot on an account with existing characters!
Some servers do not like bots, and GMs may ban the account.

## Features

- Guild, officer, say/yell/emote, whisper, system and custom channel relays, each direction configurable.
- WoW messages are posted through a channel webhook as the character, with its class icon. Without
  the Manage Webhooks permission the bot posts them itself instead.
- Guild events (online/offline, joined, left, kicked, promoted/demoted, MOTD, achievements) as cards.
- Details! damage meter reports collected into one card once the player has finished posting them.
- In-game links (items, spells, quests, achievements) become links to a database site.
- Tag Discord users from WoW with `@name` (also `@here`, `@everyone` and `"@Role With Spaces"`).
- Optional welcome whisper for new members, hourly guild announcement, and Discord role sync for
  guild members.
- Slash commands, answered as Components V2 cards:
  - `/who [name]`: look up a player, or list the online guild members when no name is given.
  - `/online`: list the online guild members.
  - `/gmotd`: show the guild message of the day.

## Discord setup

1. Create an application at https://discord.com/developers/applications and add a bot. Turn off
   "Public Bot".
2. Under **Privileged Gateway Intents**, enable **PRESENCE INTENT**, **SERVER MEMBERS INTENT** and
   **MESSAGE CONTENT INTENT**. The bot refuses to start without them.
3. Copy the bot token. Use it as `DISCORD_TOKEN` (or base64-encoded as `DISCORD_TOKEN_BASE64`).
4. Invite the bot with both scopes, `bot` and `applications.commands` (slash commands):
   `https://discord.com/oauth2/authorize?client_id=CLIENT_ID&scope=bot+applications.commands`
5. Give the bot these permissions on the relay channels: View Channel, Send Messages, Embed Links,
   Read Message History, and **Manage Webhooks** (character name and class icon).
   For role sync, it also needs **Manage Roles**, and its own role must sit above the synced role.

To see channel IDs, enable Developer Mode in Discord (User Settings > Advanced).

## Run with Docker or Coolify

The image is built from this repository (`Dockerfile`). It is an empty `scratch` image running as
user 10001, with a health check: `/wowchat --healthcheck` fails when the bot has not been in the world for
120 s, and Docker marks the container unhealthy after three failed checks a minute apart. On SIGTERM the bot logs out of WoW and exits within 5 seconds.

```bash
# write a .env file next to docker-compose.yml (it lists every variable)
docker compose up -d
```

**Coolify:** add the repository as an application, set the variables in the Environment tab, and
deploy.

### Environment variables

`docker-compose.yml` lists every variable with its default. The main ones:

| Variable | Meaning |
|---|---|
| `DISCORD_TOKEN` / `DISCORD_TOKEN_BASE64` | Bot token (the base64 one wins when both are set) |
| `GUILD_CHAT_CHANNEL_ID`, `OFFICER_CHAT_CHANNEL_ID` | Discord channels (ID or name) for guild and officer chat |
| `WOW_VERSION` | See the table above |
| `WOW_REALMLIST`, `WOW_REALM` | Logon server address, and the realm name exactly as in the realm list (without PvP/PvE) |
| `WOW_ACCOUNT`, `WOW_PASSWORD`, `WOW_CHARACTER` | The bot's account and character |
| `WOW_PLATFORM` | `Mac` (default) or `Windows`; leave `Mac` unless the server blocks Mac logins |
| `ITEM_DATABASE`, `LINK_URL_ITEM`, `LINK_URL_SPELL`, `LINK_URL_QUEST`, `LINK_URL_ACHIEVEMENT` | Where in-game links point (`{id}` = the linked ID) |
| `SYSTEM_MESSAGES_ENABLED`, `ACHIEVEMENT_ANNOUNCEMENTS_ENABLED`, `DETAILS_REPORTS_ENABLED` | Feature switches (0/1) |
| `DISCORD_WEBHOOK_RELAY`, `CLASS_ICON_BASE_URL` | Post as the character (1) or as the bot (0); where the class icons are served |
| `GUILD_ROLE_SYNC_ENABLED`, `GUILD_ROLE_ID` | Give guild members a Discord role |
| `GUILD_WELCOME_MESSAGE_ENABLED`, `GUILD_WELCOME_MESSAGE`, `GUILD_WELCOME_MESSAGE_MIN_LEVEL` | Welcome whisper |
| `GUILD_HOURLY_ANNOUNCEMENT_ENABLED`, `GUILD_HOURLY_ANNOUNCEMENT_MESSAGE` | Hourly guild chat line |
| `WOW_HARDWARE_ID`, `WOW_ATTESTATION_BUILD`, `WOW_ATTESTATION_DIR` | Conquest of Azeroth only, see below |

**Conquest of Azeroth:** the server asks the bot to prove an approved client build at login and at
random times. Put a copy of the approved client program (the `.exe`) into the host folder that is
mounted at `/app/attestation` (`./attestation`, or the folder `WOW_ATTESTATION_DIR` names); the newest
file there is used. The folder must be readable by user 10001. Never commit that file.
`WOW_HARDWARE_ID` sets the text the login hardware ID is derived from (unset: the account name;
`off`: none).

## Configuration file (optional)

Environment variables cover the usual setup. For more (custom channel relays, message formats,
guild event formats, filters), write a `wowchat.toml` and pass its path as the first argument. The
built-in defaults are in [`src/config/defaults.toml`](src/config/defaults.toml): copy the sections you
want to change. Values in the file override the defaults, and environment variables override the file. Unknown
keys are refused at start-up, so a typo does not go unnoticed. A file with its own
`[[chat.channels]]` list keeps it as written: `GUILD_CHAT_CHANNEL_ID`, `OFFICER_CHAT_CHANNEL_ID` and
`SYSTEM_MESSAGES_ENABLED` then no longer change the channels.

With Docker Compose, mount it and pass the path:

```yaml
    volumes:
      - ./wowchat.toml:/app/wowchat.toml:ro
    command: ["/app/wowchat.toml"]
```

Sections: `[discord]`, `[wow]`, `[guild.<event>]` (`enabled`, `format`), `[[chat.channels]]`
(`direction` = `wow_to_discord`, `discord_to_wow` or `both`; `wow = { type, channel, format, id }`;
`discord = { channel, format }`; optional `filters`), and `[filters]` (`enabled`, `patterns`, as
regular expressions).

**Coming from the old `wowchat.conf` (HOCON):** the keys and sections are the same; only the syntax
changes. `key=value` becomes `key = "value"` (quote strings), `{ ... }` blocks become `[section]`
headers, and each entry of the `channels` list becomes a `[[chat.channels]]` block.

## Build from source

Needs Rust (the version is pinned in `rust-toolchain.toml`).

```bash
cargo build --release          # target/release/wowchat
cargo test
docker build -t wowchat .      # the production image
```

Run it with the variables in the environment or in a `.env` file in the working directory
(`--env-file <path>` names another): `target/release/wowchat [wowchat.toml]`.
`--realm-only` logs into the realm list and stops, to check the account and realmlist.

## Rollback

Every release is a commit on `master`, and Coolify deploys `master`. To roll back, redeploy the
previous `master` commit in Coolify. The last version of the earlier Scala/Java bot is in the git
history, just before the `v2.0.0` merge.
