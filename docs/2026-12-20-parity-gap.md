# WoWChat Rust rewrite — parity gap vs Scala `master` (2026-12-20)

Scope: every behaviour on `master` (Scala) that `rust-rewrite` (HEAD 7075e6f) does not implement, or
implements differently. Scala paths are `src/main/scala/wowchat/<path>` on `master`
(`git show master:src/main/scala/wowchat/<path>`); line numbers are real file lines.
Legend: **MISSING** = not in Rust; **PARTIAL** = some of it is there; **DIFF** = present but behaves
differently; **DONE** = in Rust (listed only where it helps to know the boundary).

Rust today (for orientation): `src/game/session.rs` handles AUTH_CHALLENGE/RESPONSE, CHAR_ENUM,
LOGIN_VERIFY_WORLD, MESSAGECHAT + GM_MESSAGECHAT, NAME_QUERY (+ queue), INVALIDATE_PLAYER, MOTD,
SERVER_MESSAGE, NOTIFICATION (log), CHANNEL_NOTIFY (log), TIME_SYNC, WARDEN, CLIENT_ATTESTATION,
ping/keep-alive/roster-request timers, join channels, logout — **WotLK/CoA only**
(`run_session` returns `Refused("<exp> is not supported yet")` for every other expansion,
session.rs:83-88). `GameEvent` = Connected / InWorld / Chat / Disconnected / LoginRefused;
`GameCommand` = SendChat / Logout. `DiscordCommand` = Post / Relay / Presence. Bridge does routing,
links, colour strip, custom emoji, tags (+ failure whisper), markdown escape, formats, filters,
webhook relay, dot commands, 255-split, reply-as-`@Name`.

---

## (A) Game session features

### A1. Guild query (guild name + rank names) — MISSING
Scala `game/GamePacketHandler.scala`
- `queryGuildName` 165-169: on world join, **only if `guildGuid != 0`**, send `CMSG_GUILD_QUERY`
  (0x54) body `u32 LE guildGuid` (4 bytes). Called from `handle_SMSG_LOGIN_VERIFY_WORLD` 458-461,
  before the first roster request.
- `handleGuildQuery` 489-501 (`SMSG_GUILD_QUERY` 0x55): `skip 4` (guild id), `name cstring`, then
  exactly 10 rank cstrings; ranks kept as `Map[index 0..9 → name]` with empty names dropped.
  Stored in `guildInfo: GuildInfo(name, ranks)`.
- Used by: who cards (guild name of offline members, `<Guild> online` title), MoP rank events.
- Per expansion: Cata 15595 `GamePacketHandlerCataclysm15595.scala` 203-213 (request body
  `u64 LE guildGuid, u64 LE selfGuid` 16 bytes; response `skip 4` then the base parser — i.e. skip 8 in
  total); MoP `GamePacketHandlerMoP18414.scala` 416-470 (bit-packed request and response, see C).
- Rust plug-in: `session.rs` `verify_world` (send after `InWorld`, before roster) and `handle`
  (new arm `op::SMSG_GUILD_QUERY`, opcode already in `opcodes.rs`); keep `GuildInfo` in `Session`
  or emit a new `GameEvent::GuildInfo { name, ranks }`.

### A2. Guild roster parse + state — PARTIAL (request only)
Rust sends `CMSG_GUILD_ROSTER` on world join (if guild) and every 61 s (`session.rs` 129, 158, 179)
but ignores `SMSG_GUILD_ROSTER`.
Scala `GamePacketHandler.scala`
- `handle_SMSG_GUILD_ROSTER` 586-591: `guildRoster.clear; guildRoster ++= parse;`
  then `updateGuildiesOnline` (presence, B6) and `Global.discord.syncGuildRoles(roster)` (B7).
- Vanilla layout `parseGuildRoster` 593-617: `u32 count`, `motd cstring` (stored as
  `guildMotd = Some(motd)` — the **only** place gmotd is set), `ginfo cstring`, `u32 rankCount`,
  rankCount × `skip 4`, then per member: `u64 guid`, `u8 online(bool)`, `name cstring`,
  `skip 4 rank`, `u8 level`, `u8 class`, `u32 zoneId`, **if offline** `f32 lastLogoff` (days,
  fractional), `publicNote cstring`, `officerNote cstring`.
- TBC/WotLK/CoA layout `GamePacketHandlerTBC.scala` 130-157 (WotLK inherits it): same, but each rank
  is `skip 8 + 48` (rank info + guild bank) and an extra `skip 1` ("tbc unkn", gender) after
  `u8 class`, before `u32 zoneId`.
- Model `GuildMember(name, isOnline, charClass, level, zoneId, lastLogoff, publicNote, officerNote)`
  keyed by guid (`GamePacketHandler.scala` 20).
- Timer `runGuildRosterExecutor` 91-98: fixed delay 61 s starting 61 s after world join, but it
  only sends if `now - lastRequestedGuildRoster >= 60000` ms. `updateGuildRoster` 171-174 stamps
  `lastRequestedGuildRoster`. **DIFF**: Rust ticks every 61 s without the 60 s guard (matters once
  A3 sends extra roster requests after every guild event).
- Cata/MoP roster layouts: see C.
- Rust plug-in: new arm in `Session::handle`, parser beside `chat.rs` (e.g. `game/guild.rs`);
  roster state lives in the session (needed for achievements by guid, welcome whisper level, MoP
  events) and a snapshot goes to the bridge, e.g. `GameEvent::GuildRoster(Arc<Roster>)` with
  `motd`, members, guild name.

### A3. Guild events (SMSG_GUILD_EVENT 0x92) — MISSING
Scala `GamePacketHandler.scala` `handle_SMSG_GUILD_EVENT` 503-509, `handleGuildEvent` 511-584.
- Layout: `u8 event`, `u8 numStrings`, numStrings × cstring (any trailing guid ignored).
- Event ids (`GamePackets.scala` 94-104) non-Cata: PROMOTED 0x00, DEMOTED 0x01, MOTD 0x02,
  JOINED 0x03, LEFT 0x04, REMOVED 0x05, SIGNED_ON 0x0C, SIGNED_OFF 0x0D. Cataclysm: 0x01, 0x02,
  0x03, 0x04, 0x05, 0x06, 0x10, 0x11. MoP uses the non-Cata values internally (own packets, C).
  Any other id → ignored (no roster refresh either).
- Order of checks:
  1. all strings `trim.isEmpty` → return (no roster refresh).
  2. event != MOTD and `WOW_CHARACTER.equalsIgnoreCase(strings(0))` → return (own events).
  3. config key: promoted/demoted/motd/joined/left/removed/online/offline.
  4. if `guild.<key>.enabled`: format with `%time` = `HH:mm:ss` local time (`Global.getTime`), and
     - PROMOTED/DEMOTED: `%user`=s0, `%message`=s0, `%target`=s1, `%rank`=s2
     - REMOVED: `%user`=s1 (kicker), `%message`=s1, `%target`=s0 (kicked)
     - others: `%user`=s0, `%message`=s0
     (replacement order: %time, %user, %message, %target, %rank) → `sendGuildNotification(key, text)` (B5).
  5. JOINED → welcome whisper (A9).
  6. **always** `updateGuildRoster` (immediate roster request, stamps the 60 s guard).
- Default formats (`common/Config.scala` 143-153, Rust `config/defaults.toml` already has them):
  promoted `` `[%user] has promoted [%target] to [%rank].` ``, demoted
  `` `[%user] has demoted [%target] to [%rank].` ``, online (disabled)
  `` `[%user] has come online.` ``, offline (disabled) `` `[%user] has gone offline.` ``, joined
  `` `[%user] has joined the guild.` ``, left `` `[%user] has left the guild.` ``, removed
  `` `[%target] has been kicked out of the guild by [%user].` ``, motd
  `` `Guild Message of the Day: %message` ``, achievement `%user has earned the achievement %achievement!`.
  Spec item 1 says default formats lose their backticks in Rust (cards) — not yet done in defaults.toml.
- Note: GE_MOTD does **not** update the stored gmotd; the forced roster request does.
- Rust plug-in: `Session::handle` arm `op::SMSG_GUILD_EVENT`; emit `GameEvent::GuildEvent { key, strings }`
  (or pre-formatted) → `Bridge::on_game` → new `DiscordCommand` (card or Post).

### A4. Guild achievements — MISSING (packet parsed but dropped)
Scala `GamePacketHandlerWotLK.scala` `parseChatMessage` 156-202, `handleAchievementEvent` 204-210.
- `CHAT_MSG_GUILD_ACHIEVEMENT` (0x31; MoP 0x2F) bypasses the route check; after the text:
  `skip 1` NUL, `skip 1` chat tag, `u32 LE achievementId`. Rust `chat.rs` 86-94 reads up to the text
  and returns `None` — it never reads the id.
- `handleAchievementEvent`: looks the sender guid up in the **guild roster** (not the name cache);
  unknown guid → silently dropped. Then `Discord.sendAchievementNotification(name, id)`
  (`discord/Discord.scala` 274-291): return if `guild.achievement.enabled` false
  (`ACHIEVEMENT_ANNOUNCEMENTS_ENABLED`); posts to every Discord channel routed for
  `(CHAT_MSG_GUILD, None)` only — `guild.achievement.channel` is **ignored** here; text = format with
  `%time`, `%user`=name, `%achievement` = `resolveAchievementId(id)`; plain `sendMessage`, no
  filters, no escaping.
- `resolveAchievementId` (`discord/MessageResolver.scala` 60-63):
  `s"[[$name]](${linkUrl("achievement", id)})"`, name from `achievements.csv` (`GameResources.ACHIEVEMENT`)
  or the numeric id if unknown; `linkUrl` = `LINK_URL_ACHIEVEMENT` template with `{id}` or
  `<item_database>?achievement=<id>` (default site when ITEM_DATABASE is unset/empty, per
  `MessageResolver*` classes 33/194/207/212/225: Vanilla `http://classicdb.ch`, TBC
  `http://tbc-twinhead.twinstar.cz`, WotLK `http://wotlk-twinhead.twinstar.cz`, Cata
  `https://cata-twinhead.twinstar.cz/`, MoP `http://mop-shoot.tauri.hu`; Rust LinkResolver already
  takes the expansion — default sites not re-verified here). Rust `bridge/links.rs` `LinkResolver::url` (line 80) is
  private — make it `pub`.
- Personal `CHAT_MSG_ACHIEVEMENT` (0x30) is never relayed (not a configurable type).
- MoP: `hasAchievement` bit path in its chat parser (C).
- Rust plug-in: `chat.rs::parse_chat_wotlk` returns an enum (Chat | Achievement{guid,id});
  session resolves guid via roster → `GameEvent::Achievement { name, id }`.

### A5. Data tables — MISSING
`data/achievements.csv`, `coa_areas.csv`, `pre_cata_areas.csv`, `post_cata_areas.csv` are in the
repo but nothing loads them (no `include_str!` of them in `src/`).
Scala `game/GameResources.scala` 1-31: AREA = `coa_areas.csv` if CoA, else `pre_cata_areas.csv`
for Vanilla/TBC/WotLK, `post_cata_areas.csv` for Cata/MoP; lines `id,name` split on the first comma
(name may contain commas); unknown zone → `"Unknown Zone"`. ACHIEVEMENT = `achievements.csv` for all.
Also missing in Rust: race names and genders for who cards (`GamePackets.scala` 106-151, 212-224):
Human, Orc, Dwarf, Night Elf, Undead, Tauren, Gnome, Troll, Goblin (9), Blood Elf (10), Draenei (11),
Worgen (0x16), Pandaren (0x18), Alliance Pandaren (0x19), Horde Pandaren (0x1A), else Unknown;
gender 0 Male, 1 Female, else Unknown. Class names exist (`game/classes.rs`).

### A6. /who lookup (CMSG_WHO / SMSG_WHO) — MISSING
Scala `GamePacketHandler.scala` `handleWho` 221-229, `buildWhoMessage` 241-252, `handle_SMSG_WHO`
719-760, `parseWhoResponse` 762-792.
- Request (Vanilla..Cata) `CMSG_WHO` 0x62 body: `u32 0` level min, `u32 100` level max,
  `name bytes + 0x00`, `0x00` (empty guild name), `u32 0xFFFFFFFF` race mask,
  `u32 0xFFFFFFFF` class mask, `u32 0` zones count, `u32 0` strings count. Only sent when a name is
  given (`?who name`, `/who name`).
- Response `SMSG_WHO` 0x63: `u32 displayCount`, `u32 matchCount`, displayCount × { name cstring,
  guild cstring, `u32 level`, `u32 class` (→ class name), `u32 race` (→ race name), **`u8 gender`
  except Vanilla**, `u32 zone` (→ AREA name or "Unknown Zone") }.
- Single global pending request `CommandHandler.whoRequest` (`commands/CommandHandler.scala` 18, 30):
  `WhoRequest(reply, playerName)`; a newer request overwrites an older one (responses carry no id).
  Set *before* the packet is sent (CommandHandler 97-99).
- Matching (`handle_SMSG_WHO` 719-760), name compare case-insensitive:
  1. exact online match in results → one `onlinePlayer` card.
  2. else guild roster members with `name.equalsIgnoreCase(request)` → one `offlineGuildMember`
     card each (if any → reply with them).
  3. else if results empty: roster members whose lowercase name **contains** the request →
     at most 3 offline cards; none → one `notFound(request)` card.
  4. else (approximate online results): for each of the first 3 results, a separate reply with its
     `onlinePlayer` card.
- Cards: B3. MoP request/response layout: C.
- Rust plug-in: `GameCommand::Who { name }` → session sends CMSG_WHO and answers with
  `GameEvent::WhoResult { results }`; matching against the roster is pure logic (bridge or a
  `commands` module); pending request kept with its reply target (channel id or interaction token).

### A7. Server MOTD — DONE (WotLK); Vanilla has none
TBC+ `GamePacketHandlerTBC.scala` 116-128 (`u32 lineCount`, lineCount × cstring → SYSTEM chat,
gated by `enable_server_motd`). Rust session.rs 262-271 matches. MoP layout: C.

### A8. Hourly guild announcement — MISSING
Scala `GamePacketHandler.scala` `runHourlyAnnouncementExecutor` 100-117, started on world join (457).
- If `guild.hourly_announcement.enabled` (`GUILD_HOURLY_ANNOUNCEMENT_ENABLED`): fixed delay,
  **initial delay 0** (fires right at world join), period 1 hour.
- Each tick: only if in world and `guildGuid != 0`; message =
  `GUILD_HOURLY_ANNOUNCEMENT_MESSAGE` with `\\`→`\`, then `\'`→`'`, then `\"`→`"` (in that order);
  sent as `CHAT_MSG_GUILD`; debug log `Sent hourly announcement: <msg>`.
- Default message: `Please don't forget to join our discord. The invite link you can find here https://discord.gg/blablabla`.
- Edge: the executor dies with the connection (new one per session) — so after every reconnect it
  fires again immediately.
- Rust plug-in: a fourth timer in `run_session` (parked until in world like keep-alive); config
  already parsed: `cfg.guild.hourly_announcement`.

### A9. Welcome whisper — MISSING
Scala `GamePacketHandler.scala` 561-581 (inside `handleGuildEvent`, JOINED only, after the
notification, regardless of whether the joined notification is enabled).
- If `guild.welcome_message.enabled` and strings non-empty: text = `message.replace("%user", s0)`.
- Bot level = level of the roster entry whose name equalsIgnoreCase `WOW_CHARACTER`, 0 if absent.
- `botLevel >= min_level` → whisper (`CHAT_MSG_WHISPER`, target s0), info
  `Sent welcome whisper to <name>: <msg>`; else warn
  `Cannot send welcome whisper to <name>: Bot level is <lvl>, minimum level <min> is required for whispers`.
- Defaults: disabled, `Welcome to the guild, %user! We're glad to have you join us.`, min_level 10.
  Env: `GUILD_WELCOME_MESSAGE_ENABLED`, `GUILD_WELCOME_MESSAGE`, `GUILD_WELCOME_MESSAGE_MIN_LEVEL`.
- Rust plug-in: session (has roster) sends the whisper itself, or bridge returns
  `Action::Game(GameCommand::SendChat{tp: WHISPER, ..})`.

### A10. Name query / player cache — DONE with DIFFs
- Scala caches names in `LRUMap` of 10 000 entries (`common/LRUMap.scala`, `GamePacketHandler.scala`
  50); Rust `HashMap` unbounded (`session.rs` 68).
- Scala adds to the cache **only when queued messages existed** (`handle_SMSG_NAME_QUERY` 356-367);
  Rust always inserts. Harmless.
- Vanilla/TBC name query response (base `parseNameQuery` 369-378): `u64 LE guid` (not packed),
  name, realm cstring, `u32 race`, `u32 gender`, `u32 class`. Rust only has the WotLK packed-guid
  parser (`chat::parse_name_query_wotlk`). MoP: C.

### A11. Custom channel join — DONE with a DIFF
`ChatChannelIds.getId` (`GamePackets.scala` 351-373) matches on
`channel.takeWhile(_ != ' ').toLowerCase` — `"General - Stormwind"` → General (1). Rust
`session.rs::channel_id` 190-200 lowercases the **whole** name → 0. Also `GUILD_RECRUITMENT` is
0x19 only for TBC/WotLK, 0x00 for Vanilla/Cata/MoP (Rust hard-codes 0x19).
Join layouts per expansion: Vanilla `name\0 password\0(empty)` (base 479-483, no id);
TBC/WotLK `u32 id, u8 0, u8 1, name\0, \0` (Rust has this); Cata/MoP: C.

### A12. Chat, whispers, server messages, notifications, channel notify — DONE for WotLK
Whispers relay/send like any configured type. Vanilla/TBC/Cata/MoP parsers: C.
Edge kept by Rust: system messages with guid 0 skip the name query.

### A13. Disconnect timing / idle — DIFF (minor)
Scala pipeline `IdleStateHandler(60, 120, 0)` (`game/GameConnector.scala`): reader idle 60 s **and
writer idle 120 s** close the connection. Rust only reader idle 60 s (`session.rs` 29). Writer idle
never fires in practice (ping every 30 s).

### A14. CoA attestation, Warden, logout, reconnect — DONE (WotLK). Warden variants: C.

---

## (B) Discord / command features

All of B is MISSING in Rust unless noted. Config is parsed but unused for B1-B9 (see "Config
parsed but ignored" at the end).

### B1. Text commands `?who`, `?online`, `?gmotd`
Scala `commands/CommandHandler.scala` `apply` 79-121, called from `discord/Discord.scala`
`onMessageReceived` 466.
- Gate: `isCommandChannel(channelName)` 40-43 — `enable_commands_channels` empty → every channel;
  else contains the **lowercase channel name** (names only, never ids). Command handling runs
  **before** the route lookup: commands work in any text channel the bot sees, configured for relay
  or not. Rust `Bridge::on_discord` returns early when the channel has no route (bridge/mod.rs 236) —
  command handling must go before that.
- Parse: must start with `?`; rest split on `" "`; command = first token lowercased; argument =
  second token only if its length ≤ 16 (`MAX_NAME_LENGTH`), else none.
- `who`/`online` with argument → who lookup (A6), reply = each container posted as its own
  Components V2 message to the channel. Without argument (or argument too long) → guild online
  cards (B3). `?online Name` also does a who lookup.
- `gmotd` → `handleGmotd` (`GamePacketHandler.scala` 231-239): if a gmotd is known, text =
  `guild.motd.format` with `%time`, `%user`→"", `%message`→motd, posted as plain text; if none is
  known, **nothing is posted** and the message is still swallowed.
- Not connected (`Global.game` empty, i.e. no TCP session) → `Bot is not online.` (plain text),
  swallowed. Note `Global.game` is set on TCP connect, before world join.
- Any other `?xyz` → MatchError → `false` → relayed to WoW as normal chat.
- Swallowed commands are never relayed to WoW.
- Rust plug-in: new `commands` module; `Bridge::on_discord` checks it first; needs
  `GameCommand::Who`, roster/gmotd snapshot in the bridge, `DiscordCommand::Components{channel_id, cards}`.

### B2. Slash commands `/who [name]`, `/online`, `/gmotd`
Scala `CommandHandler.scala` 32-38, 45-75; `Discord.scala` `registerSlashCommands` 385-401,
`onSlashCommandInteraction` 403-414.
- Definitions (verbatim): `who` "Look up a player, or list online guild members when no name is
  given", option `name` STRING "Character name", optional, max length 16; `online` "List online guild
  members"; `gmotd` "Show the guild message of the day".
- Registered with `guild.updateCommands()` **per Discord server**, once per process start (first
  READY/CONNECTED only). Logs `Registered slash commands in Discord server <name>` /
  `Failed to register slash commands in Discord server <name> (was the bot invited with the applications.commands scope?): <error>`.
- Handling: not from a guild → ephemeral `Commands only work in a server.`; channel not a command
  channel (by name) → ephemeral `Commands are not enabled in this channel.`; game not connected →
  ephemeral `Bot is not online.`; else `deferReply()` (public) and replies via the hook, one
  follow-up message per container:
  `/who name` (trimmed, non-empty) → who lookup; `/who` or `/online` → guild online cards;
  `/gmotd` → gmotd text or `No guild message of the day is set.`; other → `Unknown command /<name>`.
  Exceptions logged `Error handling slash command /<name>`.
- Spec additions (not in Scala): `/who` autocomplete from the roster, `/online` Refresh button,
  keep commands in sync (spec "Discord features" 3).
- Rust plug-in: `discord/mod.rs` — handle `Event::InteractionCreate` in `run_shard`, register via
  `http.interaction(app_id).set_guild_commands` on first Ready per guild; new
  `DiscordEvent::Command{..}` and `DiscordCommand::InteractionReply/Followup{token, ..}`.

### B3. Components V2 cards (who / online / not found)
Scala `discord/WhoMessages.scala` 1-124 (Rust needs Components V2 message flag 1<<15 via
twilight-http `create_message().flags(IS_COMPONENTS_V2).components(..)`).
- Colours: online 0x2ECC71, offline 0x95A5A6, not found 0xE74C3C, guild list 0x3498DB. Max text per
  container 3500 chars.
- `card(color, header, body, footer)` = Container[ TextDisplay(header), Separator(divider, SMALL),
  TextDisplay(body), TextDisplay("-# " + footer) ] with accent colour.
- header = `"## " + esc(name)` + (guild ? `"\n<" + esc(guild) + ">"`). `esc` replaces `*` `_` `~`
  `` ` `` with backslash-escaped versions (WhoMessages 121-123; no `\`, `|`, `#`).
- `onlinePlayer(r)`: header(name, guild if non-empty), body
  `**Level** <lvl>  ·  **Class** <cls>  ·  **Race** <race>\n**Zone** <zone>`, footer `🟢 Online`
  (gender parsed but not shown).
- `offlineGuildMember(m, cls, guildName)`: body
  `**Level** <lvl>  ·  **Class** <cls>\n**Last seen** <lastSeen> ago in <zone>`, footer `⚫ Offline`.
  `lastSeen` from `lastLogoff` days: days = int, hours = int((x*24)%24), minutes = int((x*24*60)%60);
  parts `"<n> day(s)"` if >0, `"<n> hour(s)"` if >0, always `"<n> minute(s)"` (plural when ≠1),
  joined `", "`. Note an online roster member matched in step 2 of A6 still renders as offline
  with lastLogoff 0 (`0 minutes ago`) — Scala quirk.
- `notFound(name)`: Container[TextDisplay(`No player named **<esc(name)>** is currently playing.`)], 0xE74C3C.
- `guildOnline(guildName, members)`: title = `<esc(guild)> online` or `Guild members online`;
  footer `<n> guildie(s) online`; empty → one card(`## <title>`, `Currently no guildies online.`, footer);
  lines `**<esc(name)>**  ·  <level> <class>  ·  <zone>`; chunked at 3500 chars (newline-joined);
  first container starts `TextDisplay("## <title>")` + divider, last ends divider +
  `TextDisplay("-# <footer>")`. Members: roster online, excluding `WOW_CHARACTER`
  (equalsIgnoreCase), sorted by name (case-sensitive), class via class table
  (`GamePacketHandler.scala` 133-144).
- Spec additions: class icon `Thumbnail` accessories in who/online cards (spec item 2).

### B4. Details! report cards
Scala `discord/DetailsReports.scala` 1-196; hook in `Discord.scala` `sendMessageFromWow` 218-226,
`sendDetailsReport` 204-216. Toggle `DETAILS_REPORTS_ENABLED` (`discord.enable_details_reports`,
default true). Plan 2 relays the lines one by one today.
- Where: inside `sendMessageFromWow`, only when a route exists for `(tp, channel)`, only for player
  messages (`from` defined), on the text **after** link resolution, colour strip and emoji resolution,
  **before** tag resolution / markdown escape. Key = (tp, lowercase channel, sender).
- `offer(key, msg)`: header regex `(?i)^\s*Details!\s*:?\s+(.+?)\s*$` → flush any pending report for
  the key, start a new one with `msg.trim`, schedule flush, swallow. Else if a report is pending and
  the line matches `^\s*\d+\.\s+\S.*$` and rows < 40 → append `trim`, reschedule, swallow. Else if
  pending → flush, and the line is relayed normally. Else relay normally.
- Idle flush 5000 ms after the last line (each line restarts it); flush only if the same report is
  still pending.
- Send per route: plain = header + rows joined `\n`; filtered with that route's discord filters (or
  the global ones); log `"[FILTERED ]WoW->Discord(<channel>) Details! report by <sender>:\n<plain>"`;
  unless filtered, post `render(report)` containers.
- `render`: strip the `Details!:` prefix via header regex; split with
  `^(.+?)(?:\s+for\s+(.+?))?(?:\s*\[([^\]]+)\])?$` into title/target/time; emoji+colour by lowercase
  title: contains "heal" 💚 0x2ECC71, "taken" 🛡️ 0xE67E22, "death" 💀 0x7F8C8D, "damage"|"dps" ⚔️
  0xC0392B, else 📊 0xF1C40F (checked in that order). Title block `## <emoji> <esc(title)>` +
  `\n` + (`**<esc(target)>**`, `esc(time)` joined `  ·  `) if any. Rows via
  `^\s*(\d+)\.\s+(.+?)(?:\s+\.+)?\s+(\d[\d.,]*\s*[KkMmBbGg]?)(?:\s*\((.*)\))?\s*$` →
  `<rank> **<esc(name.trim)>**  ·  **<esc(amount)>**  ·  <extra parts split on "," trimmed>`; rank 1 🥇,
  2 🥈, 3 🥉, else `` `n.` ``; unmatched row → `esc(row)`; no rows → `No entries.`. Footer
  `Details! report by <esc(sender)>` + `  ·  <n> entr(y|ies)` when rows. Chunk 3500 like B3.
  `esc` here also escapes `\`, `|`, `#` (DetailsReports 192-195).
- Rust plug-in: `bridge/details.rs` (collector state in `Bridge`; the 5 s timer needs a tick/deadline
  in `main.rs` relay loop, e.g. `Bridge::next_deadline()` + `Bridge::on_tick()`).

### B5. Guild notifications with per-event channel
Scala `Discord.scala` `sendGuildNotification` 262-272 + map building in `onStatusChange` 345-367.
- `guildEventsToDiscord`: for each **enabled** notification config with a `channel` set, bind key →
  every Discord text channel whose name equalsIgnoreCase it or whose id equals it.
- Send: channels bound for the key, else **all channels routed for `(CHAT_MSG_GUILD, None)`**
  (WoW→Discord guild routes). Log `WoW->Discord(<channel>) <message>`; plain `sendMessage`
  (2000-char split); no filters, no escaping, no webhook.
- Env: none for per-event channels (config file only: `guild.<event>.channel`).
- Spec: one small accent-coloured Components V2 card per event, text = configured format.

### B6. Presence (guildies online / realm status)
Scala `Discord.scala` 103-117, `GamePacketHandler.scala` 146-163, `WoWChat.scala` 73, 88.
- Realm status = `ActivityType.CUSTOM_STATUS`: realm name on world join, `Connecting...` on
  disconnect, `Login refused` on refusal — **DONE** in Rust (`bridge/mod.rs` on_game).
- Guild status = `ActivityType.WATCHING` with `"<n> guildie(s) online"` after **every** roster
  response, n = `roster.count(online) - 1` (assumes the bot is in the roster; can be -1),
  "guildie" when n == 1 — **MISSING**. It replaces the realm-name status right after world join for
  characters in a guild. Rust `set_presence` only sends `ActivityType::Custom`; spec says "custom
  status with guildies online / realm state (as today)" — Watching vs Custom needs a call.
- Last status re-applied on Discord reconnect — DONE.

### B7. Role sync from officer notes
Scala `Discord.scala` `syncGuildRoles` 119-202, called after every roster parse.
- Return if `guild.role_sync` absent/disabled (`GUILD_ROLE_SYNC_ENABLED`) or `role_id` unset
  (`GUILD_ROLE_ID`). Pattern default `(?:^|(?<=\s))@?([a-zA-Z0-9_.]{2,80})(?=$|\s)` (lookbehind →
  needs `fancy_regex`, already a dependency).
- For every Discord guild the bot is in: role by id; if missing → warn
  `Role with ID <id> not found in Discord guild <guild>` and **return from the whole sync** (Scala
  non-local `return` — later guilds are skipped too).
- Add: for each roster member with a non-empty officer note, iterate all regex matches; take
  group 1, strip a leading `@`, lowercase; find a guild member whose **username** (`User.getName`,
  not nick/display name) lowercased equals it; the first such hit per note wins (`foundMatch`);
  record the username; if the member lacks the role → add it, log
  `Assigned role <role> to Discord user <user> (matched with WoW character <char>)` / error
  `Failed to assign role to <user>: <err>`. Per-note exceptions logged
  `Error processing officer note for <char>: <err>`.
- Remove: every guild member who has the role and whose lowercase username is not in the recorded set
  → remove, log `Removed role <role> from Discord user <user> (not found in officer notes)` /
  `Failed to remove role from <user>: <err>`. Outer errors `Error in syncGuildRoles: <err>`.
- Needs Manage Roles and member cache with roles (Scala `MemberCachePolicy.ALL` + GUILD_PRESENCES
  intent; Rust requests members with `RequestGuildMembers` per GuildCreate, discord/mod.rs 167-171).
- Rust plug-in: `Directory` needs members with user id, username and role ids; new
  `DiscordCommand::AddRole/RemoveRole {guild_id, user_id, role_id}`; logic in `bridge/role_sync.rs`
  triggered by `GameEvent::GuildRoster`.

### B8. Welcome whisper — game side, see A9. Hourly announcement — A8.

### B9. Achievement notifications — see A4 (spec: card with a link button to the achievement URL).

### B10. Tag failure whisper — DONE (`bridge/mod.rs` 213-225, `DISCORD_TAG_FAILED…` = config
`enable_tag_failed_notifications`). Matches Scala `Discord.scala` 252-257 (whisper to sender + post
error in channel).

### B11. Other Discord-side differences
- Scala `sendMessage` splits at 2000 chars at the last space (`Discord.scala` 29-59); Rust
  `text::split_for_discord` — DONE (not re-verified here).
- Scala intents include `GUILD_PRESENCES`; Rust omits it (deliberate, members requested instead).
- Spec-new, no Scala source: login/disconnect notice cards, guild-event cards, achievement card with
  link button, default formats without backticks.
- Version check `WoWChat.checkForNewVersion` (`WoWChat.scala` 106-122) fetches
  `https://api.github.com/repos/fjaros/wowchat/releases/latest` and logs a banner when the tag is not
  `v1.4.0` — not ported; needs a decision (fork no longer tracks fjaros; probably drop).
- Scala logback (`src/main/resources/logback.xml`) sets logger `wowchat` to **WARN**, so Scala's
  info lines never showed in production; Rust logs info by default (`RUST_LOG` overrides). Not a gap.

---

## (C) Per-expansion protocol differences vs the WotLK/CoA path in Rust

Prerequisite in Rust: `run_session` must stop refusing non-WotLK (session.rs 83-88); opcodes need
per-expansion tables (`game/opcodes.rs` has only `mod wotlk`); `GameCodec` encoder hard-codes the
WotLK `CMSG_AUTH_CHALLENGE` id 0x01ED as the plain packet (codec.rs `encode`); chat type numbers are
TBC+ only (`chat.rs` `tp`).

### C0. Realm (logon) server — DONE for all expansions
Vanilla vs TBC+ realm list (`realm/RealmPacketHandlerTBC.scala`), proof length 25/31, protocol
byte 3/8, Vanilla build-suffix strip: Rust `realm/codec.rs`, `realm/packets.rs`. CRC hash table
covers 4544…12340 (Mac/Win as Scala); 15595/18414 send 20 zero bytes as in Scala (unverified).

### C1. Header crypt — PARTIAL
`game/GameConnector.scala`: Vanilla `GameHeaderCrypt` (raw session key, add/xor stream), TBC
`GameHeaderCryptTBC` (key = HMAC-SHA1(seed 38A78315F8922530719867B18C04E2AA, K)), WotLK and **Cata**
`GameHeaderCryptWotLK` (RC4-drop1024, server seed CC98AE04E897EACA12DDC09342915357, client seed
C2B3723CC6AED9B5343C53EE2F4367CE), **MoP** `GameHeaderCryptMoP` (same RC4 scheme, server seed
08F1959F47E5D2DBA13D778F3F3EE700, client seed 40AAD39226714347 3A3108A6E7DC982A).
Rust `crypto/header.rs` has Basic/Tbc/Wotlk; **MoP seeds MISSING** (+ KAT in
`tests/fixtures/kat/header_crypt.json`, which has basic/tbc/wotlk only).

### C2. Framing / codec — PARTIAL
- Decoder: Vanilla/TBC 4-byte header (`u16 BE size incl. 2`, `u16 LE id`), no large header —
  Rust supports via `large_headers=false`. WotLK/Cata: 5-byte header when first decrypted byte has
  0x80 — DONE.
- **Cata compression MISSING** (`GamePacketDecoderCataclysm.scala`): if `id & 0x8000`, body =
  `u32 LE decompressedSize` + zlib stream; one `Inflater` **per connection, kept across packets**
  (streaming context); new id = `id ^ 0x8000`.
- **MoP MISSING** (`GamePacketDecoderMoP.scala`): plain header `u16 LE size-incl-2, u16 LE id`;
  encrypted header 4 bytes → `raw = u32 LE`, `id = raw & 0x1FFF`, `size = raw >>> 13` (no -2);
  compressed when `id == SMSG_COMPRESSED_DATA 0x1568`: `u32 LE size`, `skip 8` (adler checksums),
  raw deflate (no zlib header, `Inflater(true)`, persistent per connection); in the decompressed
  data the first `u16 LE` is the real id, then `skip 2`.
- Encoder: base (Vanilla..WotLK) plain only for `CMSG_AUTH_CHALLENGE` (4-byte header), else 6-byte
  header `u16 BE size(body+4)`, `u16 LE id`, `00 00`, encrypted. Cata: also plain for
  `WOW_CONNECTION` 0x4F57; Cata `CMSG_AUTH_CHALLENGE` is 0x0449. **MoP encoder MISSING**
  (`GamePacketEncoderMoP.scala`): always 4-byte header; plain = `u16 LE (size+2)`, `u16 LE id`;
  encrypted = `u32 LE (size << 13 | id & 0x1FFF)` encrypted; MoP `CMSG_AUTH_CHALLENGE` 0x00B2.

### C3. Opcode tables — MISSING for all but WotLK
- Vanilla = base `GamePackets.scala` 10-43 (same numbers as WotLK for the shared ones; **no**
  GM_MESSAGECHAT, MOTD, KEEP_ALIVE, TIME_SYNC handling, no CLIENT_ATTESTATION).
- TBC `GamePacketsTBC.scala`: `SMSG_GM_MESSAGECHAT 0x03B2`, `SMSG_MOTD 0x033D`, `CMSG_KEEP_ALIVE 0x0406`.
- WotLK `GamePacketsWotLK.scala`: GM 0x03B3, KEEP_ALIVE 0x0407, attestation 0x06E6/0x06E7 (Rust has).
- Cata 15595 `GamePacketsCataclysm15595.scala` (full list): CMSG_CHAR_ENUM 0x0502, SMSG_CHAR_ENUM
  0x10B0, CMSG_PLAYER_LOGIN 0x05B1, CMSG_LOGOUT_REQUEST 0x0A25, CMSG_NAME_QUERY 0x2224,
  SMSG_NAME_QUERY 0x6E04, CMSG_WHO 0x6C15, SMSG_WHO 0x6907, CMSG_GUILD_QUERY 0x4426,
  SMSG_GUILD_QUERY 0x0E06, CMSG_GUILD_ROSTER 0x1226, SMSG_GUILD_ROSTER 0x3DA3, SMSG_GUILD_EVENT
  0x0705, SMSG_MESSAGECHAT 0x2026, SMSG_GM_MESSAGECHAT 0x6434, CMSG_JOIN_CHANNEL 0x0156,
  SMSG_CHANNEL_NOTIFY 0x0825, SMSG_NOTIFICATION 0x14A0, CMSG_PING 0x444D, SMSG_AUTH_CHALLENGE 0x4542,
  CMSG_AUTH_CHALLENGE 0x0449, SMSG_AUTH_RESPONSE 0x5DB6, SMSG_LOGIN_VERIFY_WORLD 0x2005,
  SMSG_SERVER_MESSAGE 0x6C04, SMSG_WARDEN_DATA 0x12E7, CMSG_WARDEN_DATA 0x12E8,
  SMSG_INVALIDATE_PLAYER 0x6325, CMSG_KEEP_ALIVE 0x0015, SMSG_TIME_SYNC_REQ 0x3CA4,
  CMSG_TIME_SYNC_RESP 0x3B0C, WOW_CONNECTION 0x4F57, SMSG_MOTD 0x0A35; chat send opcodes
  CHANNEL 0x1D44, EMOTE 0x1156, GUILD 0x3956, OFFICER 0x1946, SAY 0x1154, WHISPER 0x0D56, YELL 0x3544
  (AFK 0x0D44, BATTLEGROUND 0x2156, DND 0x2946, PARTY 0x1D46 defined, unused). No CMSG_MESSAGECHAT.
- MoP 18414 `GamePacketsMoP18414.scala` (overrides on top of Cata): chat send CHANNEL 0x00BB,
  EMOTE 0x103E, GUILD 0x0CAE, OFFICER 0x0ABF, SAY 0x0A9A, WHISPER 0x123E, YELL 0x04AA (AFK 0x0EAB,
  DND 0x002E, PARTY 0x109A); CMSG_CHAR_ENUM 0x00E0, SMSG_CHAR_ENUM 0x11C3, CMSG_PLAYER_LOGIN 0x158F,
  CMSG_LOGOUT_REQUEST 0x1349, CMSG_NAME_QUERY 0x0328, SMSG_NAME_QUERY 0x169B, CMSG_GUILD_QUERY
  0x1AB6, SMSG_GUILD_QUERY 0x1B79, CMSG_WHO 0x18A3, SMSG_WHO 0x161B, CMSG_GUILD_ROSTER 0x1459,
  SMSG_GUILD_ROSTER 0x0BE0, SMSG_MESSAGECHAT 0x1A9A, CMSG_JOIN_CHANNEL 0x148E, SMSG_CHANNEL_NOTIFY
  0x0F06, SMSG_NOTIFICATION 0x0C2A, CMSG_PING 0x0012, SMSG_AUTH_CHALLENGE 0x0949,
  CMSG_AUTH_CHALLENGE 0x00B2, SMSG_AUTH_RESPONSE 0x0ABA, SMSG_LOGIN_VERIFY_WORLD 0x1C0F,
  SMSG_SERVER_MESSAGE 0x0302, SMSG_WARDEN_DATA 0x0C0A, CMSG_WARDEN_DATA 0x1816,
  SMSG_INVALIDATE_PLAYER 0x102E, CMSG_KEEP_ALIVE 0x1A87, SMSG_TIME_SYNC_REQ 0x1A8F,
  CMSG_TIME_SYNC_RESP 0x01DB, SMSG_MOTD 0x183B, SMSG_GUILD_MOTD 0x0B68, SMSG_GUILD_RANKS_UPDATE
  0x0A60, SMSG_GUILD_INVITE_ACCEPT 0x0B69, SMSG_GUILD_MEMBER_LOGGED 0x0B70, SMSG_GUILD_LEAVE 0x0BF8,
  SMSG_COMPRESSED_DATA 0x1568. SMSG_GUILD_EVENT and SMSG_GM_MESSAGECHAT keep Cata values
  (unclear whether MoP servers ever send them).

### C4. Chat type / enum differences
`GamePackets.scala` 45-104. Vanilla: SAY 0x00, GUILD 0x03, OFFICER 0x04, YELL 0x05, WHISPER 0x06,
EMOTE 0x08, TEXT_EMOTE 0x09, CHANNEL 0x0E, SYSTEM 0x0A (TBC+: 0x01, 0x04, 0x05, 0x06, 0x07, 0x0A,
0x0B, 0x11, 0x00). ACHIEVEMENT/GUILD_ACHIEVEMENT 0x30/0x31, MoP 0x2E/0x2F. Guild event ids A3.
Class id 10 = "Monk" only on MoP (Rust classes.rs has it). Language by race identical.

### C5. Vanilla (1.x) — `GamePacketHandler.scala` (base class)
- Auth session `parseAuthChallenge` 301-325: server seed = first `u32 BE` (no skip); body
  `u16 0, u32 LE build, u32 0, account\0, u32 BE clientSeed, sha1(account, 0000, clientSeed BE,
  serverSeed BE, K) (20), addonInfo` — base addon blob 30-40 (`56 01 00 00 78 9C 75 CC …`).
- Auth response: first byte = code. Codes/messages `AuthResponseCodes.getMessage`
  (`GamePackets.scala` 290-301): e.g. `Invalid game version for this server! Is your game_build in
  config correct?`, `Your account is already online! Log it off or wait a minute if already logging off.`
  (Rust uses its own `Game server refused the login (code XX)` text — DIFF in log text only).
- Char enum `parseCharEnum` 404-439: per char `u64 guid, name, u8 race, skip 7 (class..facial),
  u8 level skipped, u32 zone, u32 map, 12 xyz, u32 guildId`, then non-match skip
  `4 flags + 1 first login + 12 pet + 19*5 equipment + 5 bag`.
- Player login `u64 LE guid`.
- Chat `parseChatMessage` 639-679: `u8 tp, i32 lang (-1 → drop)`, **if CHANNEL: channel cstring then
  skip 4**, route check, `u64 guid` (self → drop unless SYSTEM), **SAY/YELL: skip 8** (target guid),
  `u32 len`, text (len-1 bytes). No GM chat, no MOTD, no keep-alive, no time sync.
- Name query: A10. Join channel: A11. Who: no gender byte (A6). Roster: A2 vanilla layout.
- Chat send (base `buildChatMessage` 196-207): same as Rust `build_chat`.

### C6. TBC 2.4.3 — `GamePacketHandlerTBC.scala`
- Auth session: **same as Vanilla** (TBC does not override `parseAuthChallenge`), with TBC addon blob
  12-23 (`D0 01 00 00 78 9C 75 CF …`).
- Keep-alive `CMSG_KEEP_ALIVE` 0x0406 at 15 s then every 30 s (27-31) — same timing as Rust.
- Char enum 42-77: like Vanilla but non-match skip `4 + 1 + 12 + 19*9 + 9`.
- Chat 79-114: `u8 tp, i32 lang (-1 drop), u64 guid (self drop), skip 4, [CHANNEL: channel cstring],
  route check, skip 8, u32 len, text, skip 1`. GM chat 0x03B2 parsed by the **same** function (no GM
  name skip — differs from WotLK). No achievement handling.
- MOTD 116-128 (as WotLK), time sync 166-175 (as WotLK), roster 130-157 (A2), join 159-164 (as WotLK).
- Name query: base (u64 guid, u32 race/gender/class).

### C7. WotLK 3.x / CoA — DONE in Rust except A1-A6/A8/A9 features
`GamePacketHandlerWotLK.scala`: auth session 65-95 (Rust `auth.rs`), packed-guid name query 97-116,
char enum 118-154, chat 156-202 (+ achievement id, A4), attestation 41-63 (CoA only).

### C8. Cataclysm 4.3.4 (15595) — `GamePacketHandlerCataclysm15595.scala` (extends WotLK)
Bit-stream helpers: `writeBits/writeBit/flushBits/writeBitSeq/writeXorByte(Seq)` 291-338 (MSB-first
bit writer, `writeXorByte` writes `b ^ 1` only when `b != 0`); reader side `common/Packet.scala`
(`readBits`, `readBit`, `readBitSeq`, `readXorByteSeq`, `resetBitReader`).
- `WOW_CONNECTION` 0x4F57 (282-289): on receipt reply opcode 0x4F57 body
  `"RLD OF WARCRAFT CONNECTION - CLIENT TO SERVER\0"`, sent unencrypted.
- Auth challenge 55-108: `skip 32`, server seed `u32 BE`; digest as WotLK; body is a scrambled layout
  of digest bytes + `u16 LE build`, `u32 LE realmId`, `u32 BE clientSeed`, then `u32 LE addonLen +
  addonInfo` (WotLK blob), then `u8 len>>5, u8 len<<3, account` — byte order verbatim in 70-105.
- Auth response 110-119: ≥17 bytes → skip 16; ≥2 → skip 1; else AUTH_FAILED; then code byte.
- Char enum 121-184 (bit-packed: 24 bits unkn, 17-bit count, per-char guid/guild bit masks and 7-bit
  name length, then byte section; race after `skip 5`; guild guid is 8 bytes here).
- Player login 186-190: bit seq 2,3,0,6,4,5,1,7 + xor bytes 2,7,0,3,5,6,1,4.
- Join channel 192-201: `u32 id, bit hasVoice 0, bit zoneUpdate 0, 8 bits nameLen, 8 bits 0
  (password len), flush, name bytes`.
- Guild query 203-213 (A1); roster request 215-221: 18 zero bytes; roster parse 223-275 (11-bit motd
  len, 18-bit count, per-member bits; online = `flags & 0x01`; lastLogoff always read; motd read at
  the end).
- Notification 277-280: 13-bit length + string.
- Chat send 21-53: `u32 LE lang`, [target: 10-bit len], 9-bit msg len, flush, then for WHISPER target
  then message, else message then target; opcode per type (C3); types other than channel/emote/guild/
  officer/say/whisper/yell throw `UnsupportedOperationException`.
- Inherits WotLK chat parser (with Cata opcodes), packed-guid name query, u64 invalidate, base who
  request/response, TBC MOTD/time sync, Cata guild event ids on SMSG_GUILD_EVENT 0x0705.
- Header crypt = WotLK RC4; decoder = WotLK + zlib (C2).

### C9. MoP 5.4.8 (18414) — `GamePacketHandlerMoP18414.scala` (extends Cata)
- Addon blob 16-41 (`30 05 00 00 78 9C 75 93 …`).
- Chat send 55-79: `u32 LE lang`; CHANNEL: 9-bit target len; 8-bit msg len; WHISPER: 9-bit target
  len; flush; whisper → target+message, else message(+target).
- Name query send 83-99 (bit/xor-packed guid, two 0 bits); response 101-149 (guid bits/xor, `hasNameData`
  bit; class byte after skip 8; 6-bit name length; declined names skipped).
- Invalidate player 151-156 (bit/xor guid; Scala comment: format unverified).
- Who request 158-176: `u32 classMask FFFFFFFF, u32 raceMask FFFFFFFF, u32 100 max, u32 0 min`, bits:
  showEnemies 1, exactName 1, requestServerInfo 0, 9 bits 0, showArena 1, 6-bit name length, 4 bits
  0 zones, 9 bits 0, 7 bits 0, 3 bits 0 words, flush, name bytes. Response 178-267 (6-bit count,
  bit-packed guids, byte section with class/race/gender/level as **bytes**, zone u32).
- Auth challenge 269-323: `skip 35`, seed u32 BE; scrambled digest layout, `u16 LE build`; addon
  length + blob; `bit 0, 11-bit account len, flush, account`. Auth response 325-327: first bit 1 →
  AUTH_OK else AUTH_FAILED.
- Char enum 329-394 (21 bits unkn, 16-bit count …); player login 396-403 (`u32 LE 0x43480000`, bit
  seq 1,4,7,3,2,6,5,0, xor 5,1,0,6,2,4,7,3).
- Join channel 405-414: `u32 id, bit 0, 7-bit name len, 7 bits 0, bit 0, flush, name`.
- Guild query 416-441 (bit/xor-packed player + guild guids, 18 bytes); response 443-470 (21-bit rank
  count, 7-bit rank name lengths, ranks keyed by `u32 id` after `skip 4` rank index).
- Chat parse 472-612: bit header (sender/channel/prefix/achievement/message flags, 11-bit sender
  name len, 7-bit channel len, 12-bit message len; message missing/empty → drop), guild guid,
  channel name, addon prefix skip, sender guid, `u8 tp`, self/route checks, optional `u32
  achievementId`, optional `u8 language` (-1 → drop), optional realm id skip 4, text. Achievement →
  A4 path.
- Server MOTD 614-624: 4-bit line count, 7-bit lengths, strings.
- Roster 626-683 (17-bit count, 10-bit motd len, 11-bit ginfo len, online = flags & 1).
- Notification 685-688: 12-bit length.
- Guild events as separate packets 694-833, each fed to `handleGuildEvent` with non-Cata ids:
  `SMSG_GUILD_MOTD` (10-bit len, motd → MOTD), `SMSG_GUILD_RANKS_UPDATE` (guid, target guid, `u32 rank`,
  rankOrder bit 1 → PROMOTED else DEMOTED; names looked up in **roster**, rank name in `guildInfo.ranks`;
  any missing → error log `GUID <g> for SMSG_GUILD_RANKS_UPDATE not found in guild roster!`,
  `Target GUID <g> for SMSG_GUILD_RANKS_UPDATE not found in guild roster!`,
  `Rank ID <r> for SMSG_GUILD_RANKS_UPDATE not found!` and drop), `SMSG_GUILD_INVITE_ACCEPT` (→ JOINED),
  `SMSG_GUILD_MEMBER_LOGGED` (online bit → SIGNED_ON/OFF), `SMSG_GUILD_LEAVE` (kicked bit → REMOVED
  with [name, kicker] else LEFT).
- Warden: `warden/WardenHandlerMoP18414.scala` — module name length 32 (not 16); encrypted length =
  leading `u32 LE` of the packet (not the whole body); every reply prefixed with `u32 LE length`;
  cheat-check digest = SHA1(key) + **SHA-256**(key) (not SHA1(key‖FEEDFACE) + MD5). Rust
  `game/warden.rs` has only the base variant; no MoP KAT.
- Header crypt MoP seeds (C1), MoP codec (C2), `WOW_CONNECTION` inherited from Cata.

---

## (D) Deployment / cut-over

**Status (Plan 5, 2026-12-20):** health check, README, CHANGELOG and the compose comment are DONE;
the notes below are the state before Plan 5.

- Env vars: every variable in master's `docker-compose.yml` / `wowchat.conf` is mapped in
  `src/config/env.rs` `ENV_MAP` (DISCORD_TOKEN, DISCORD_TOKEN_BASE64, ITEM_DATABASE, LINK_URL_*,
  DETAILS_REPORTS_ENABLED, WOW_PLATFORM, WOW_VERSION, WOW_REALMLIST, WOW_REALM, WOW_ACCOUNT,
  WOW_PASSWORD, WOW_CHARACTER, WOW_HARDWARE_ID, WOW_ATTESTATION_BUILD, ACHIEVEMENT_ANNOUNCEMENTS_ENABLED,
  GUILD_WELCOME_MESSAGE(_ENABLED/_MIN_LEVEL), GUILD_ROLE_SYNC_ENABLED, GUILD_ROLE_ID,
  GUILD_HOURLY_ANNOUNCEMENT_ENABLED/_MESSAGE, GUILD_CHAT_CHANNEL_ID, OFFICER_CHAT_CHANNEL_ID,
  SYSTEM_MESSAGES_ENABLED) plus new DISCORD_WEBHOOK_RELAY, CLASS_ICON_BASE_URL. `WOW_ATTESTATION_DIR`
  is compose-only (host path). **Parsed but not honoured** (no behaviour behind them yet):
  DETAILS_REPORTS_ENABLED, ACHIEVEMENT_ANNOUNCEMENTS_ENABLED, GUILD_WELCOME_MESSAGE*,
  GUILD_ROLE_SYNC_ENABLED, GUILD_ROLE_ID, GUILD_HOURLY_ANNOUNCEMENT_*.
- Healthcheck: master Dockerfile has `HEALTHCHECK … ps aux | grep wowchat.jar`; branch dropped it
  (plan 1 Task 8 ruling: scratch has no `ps`). Spec's optional `wowchat --healthcheck` (heartbeat file
  in /tmp) is **not implemented** (no `--healthcheck` arg in `main.rs`; scratch image has no writable
  /tmp unless mounted — unclear).
- Dockerfile/compose on branch: Rust multi-stage → scratch, USER 10001, STOPSIGNAL SIGTERM, compose
  memory 64M/32M — DONE. The `/app/attestation` mount must be readable by uid 10001 on the host
  (Scala ran as a `wowchat` system user) — check on Coolify.
- README.md on the branch is **byte-identical to master** (still Java/Scala: "Runs as a Java program",
  `run.bat`/`run.sh`, `mvn clean package`, `wowchat.conf` HOCON, "Java Regex"). Needs the plan 5
  rewrite: Rust build/run, `wowchat.toml` instead of HOCON + conversion note, new env vars, webhook
  permission (Manage Webhooks), Manage Roles for role sync, `applications.commands` scope, per-version
  "live-verified / fixtures only" table.
- CHANGELOG: present on master, **deleted on the branch**; the spec layout lists `CHANGELOG` at the
  root — recreate (keep master's history + a Rust entry).
- Files master has that the branch deletes (merge will delete them on master): `pom.xml`,
  `src/main/scala/**`, `src/main/assembly/assembly.xml`, `src/main/resources/{logback.xml, run.bat,
  run.sh, wowchat.conf}`, `images/example{1,2,3}.png` (README links point to fjaros' repo URLs, not
  these files), `src/main/resources/*.csv` (moved to `data/`). Branch adds `.claude/settings.json`,
  `.gitattributes`, `AGENTS.md`, `CLAUDE.md`, `Cargo.*`, `assets/`, `data/`, `docs/`, `tools/`,
  `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `tests/`.
- Mounted custom `wowchat.conf` (compose comment `./wowchat.conf:/app/wowchat.conf:ro`) no longer
  works; Rust reads an optional TOML path given as the first CLI arg. Compose comment still mentions
  wowchat.conf. Local leftover: an empty **directory** `wowchat.conf/` in the working tree (untracked,
  not ignored-listed; harmless).
- Startup banner: Scala `Running WoWChat - v1.4.0`; Rust `Running WoWChat <CARGO_PKG_VERSION>`.
- No GitHub workflow on either branch (keep it that way, CLAUDE.md).

---

## Config keys Rust parses but ignores

| Key (env) | Used by (Scala) |
|---|---|
| `discord.enable_commands_channels` | B1/B2 command channel gate |
| `discord.enable_details_reports` (`DETAILS_REPORTS_ENABLED`) | B4 |
| `guild.{online,offline,promoted,demoted,joined,left,removed,motd}.{enabled,format,channel}` | A3/B5 (motd format also ?gmotd/`/gmotd`) |
| `guild.achievement.{enabled,format}` (`ACHIEVEMENT_ANNOUNCEMENTS_ENABLED`); `.channel` is ignored by Scala too | A4 |
| `guild.role_sync.{enabled,role_id,pattern}` (`GUILD_ROLE_SYNC_ENABLED`, `GUILD_ROLE_ID`) | B7 |
| `guild.welcome_message.{enabled,message,min_level}` (`GUILD_WELCOME_MESSAGE*`) | A9 |
| `guild.hourly_announcement.{enabled,message}` (`GUILD_HOURLY_ANNOUNCEMENT_*`) | A8 |

Used: token(s), dot commands + whitelist, tag-failed notifications, item_database, link_urls,
webhook_relay, class_icon_base_url, all `wow.*` (locale only in the realm challenge), channels,
filters.

## Open questions surfaced by this inventory
1. Guild-count presence: Scala uses `Watching <n> guildies online`; Rust only has custom status. Keep Watching?
2. Drop the fjaros version check (`checkForNewVersion`)?
3. Fix the Scala quirks or copy them: channel-id lookup on the first word (Rust currently differs),
   role-sync abort on the first guild without the role, online roster members shown as "offline" in
   `/who` step 2, `?gmotd` silently swallowed when no gmotd is known, single global who request.
4. `--healthcheck`: implement (needs a writable path in the scratch image) or drop from the spec?
