# Plan 3: guild features, slash commands and cards — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Everything the Scala bot does around the guild, on WotLK/CoA, with slash commands and Components V2 cards. Other expansions' layouts come in Plan 4.

**Architecture:**
- The game session keeps the guild state: name, ranks, MOTD and roster. It sends a `GuildSnapshot` to the bridge after every roster answer, and it reports guild events, achievements and /who results as `GameEvent`s.
- The bridge turns those into card posts, role changes and presence updates.
- `discord::cards` builds the Components V2 trees. Slash commands arrive as `DiscordEvent::Command` and are answered through deferred interactions.

**Tech Stack:** twilight 0.18 (Components V2 types in `twilight_model::channel::message::component`, `MessageFlags::IS_COMPONENTS_V2`, `Client::interaction`), fancy-regex 0.21, chrono.

**Spec:** `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md`.
**Reference for every verbatim value below:** `docs/2026-12-20-parity-gap.md`. Sections are cited as `[A3]`, `[B3]` and so on, and each section gives the Scala file and lines.

## Global Constraints

- **Byte parity:** packet layouts and timers match the Scala bot byte for byte (CLAUDE.md).
- **No text commands:** `?who`, `?online` and `?gmotd` are not ported. Each becomes a slash command (user, 2026-12-20).
- **No live tests in Plans 3–5** (user, 2026-12-20). Unit tests and fixtures are the gate, then one final review.
- **Mentions:** cards and bot posts use `AllowedMentions` users-only (`send::relay_mentions`).
- **Card limits:** colours and the 3500-char chunk limit come from `[B3]`.
- **Card formats:** a card's text is the configured format. Default formats lose their surrounding backticks (spec item 1).
- **Error handling:** no `unwrap`/`expect` outside tests. Comment budget: 2 lines.

## Rulings made while planning (the Scala quirks)

- **Presence:** after each roster answer, a Custom status reading `<n> guildie(s) online`. `n` counts online members other than the bot and is never below 0. It replaces the realm-name status while the character is in a guild. Spec item 5 says "custom status".
- **Who answers:** a guild member found online in the roster gets an *online* card built from roster data (level, class, zone; no race). Scala rendered it as offline with "0 minutes ago".
- **Role sync:** a server without the role is skipped and the others still sync. Scala stopped the whole sync there.
- **`/gmotd` with no MOTD known:** replies `No guild message of the day is set.`
- **Pending who requests:** a FIFO queue of up to 5, answered in order. A request without an answer after 10 s gets the not-found card, so a deferred interaction never hangs. Scala kept only one request at a time.
- **Dropped:** the startup version check against fjaros/wowchat and the spec's optional `--healthcheck` (the scratch image has no `/tmp`; Coolify watches the process).
- **Channel ids:** a channel's id comes from its first word only (`"General - Stormwind"` → General), as in Scala `[A11]`.
- **Name cache:** capped at 10 000 entries and cleared when full. Scala used an LRU. Clearing only costs extra name queries.

## Review Focus

1. **A guild event or roster answer before the Discord `Ready`.** Nothing panics and nothing is posted. The snapshot is kept and applied when the bridge has routes. Test: `snapshot_before_ready_is_applied_later` (Task 3).
2. **A slash command while WoW is disconnected.** An ephemeral `Bot is not online.` reply within the 3 s interaction window, not a deferred reply that never resolves. Test: `command_while_offline_is_ephemeral` (Task 5).
3. **A guild online list longer than 3500 chars,** such as 80 members with long zone names. It is chunked into several containers, every TextDisplay stays ≤ 3500, and the title and footer appear once. Test: `online_list_is_chunked` (Task 2).
4. **An officer note naming a user twice or with a leading `@`,** and a member who already has the role. No duplicate add, and no removal of members still named. Test: `role_sync_plan_is_minimal` (Task 6).
5. **A Details! header followed by an ordinary chat line from the same player.** The report is flushed, then the line is relayed normally and in order. Test: `ordinary_line_flushes_the_report_first` (Task 7).

---

### Task 1: Guild query, roster and static data

**Files:**
- Create: `src/game/guild.rs`, `src/game/data.rs`, `tests/game_guild.rs`
- Modify: `src/game/session.rs`, `src/game/events.rs`, `src/game/mod.rs`, `src/game/opcodes.rs`

**Interfaces:**
- Produces:
  - `game::guild::{GuildMember, GuildSnapshot, parse_guild_query_wotlk(&[u8]) -> Option<(String, BTreeMap<u8,String>)>, parse_roster_tbc(&[u8]) -> Option<(String /*motd*/, Vec<(u64, GuildMember)>)>}`.
  - `GuildMember { name, online: bool, class: u8, level: u8, zone: u32, last_logoff_days: f32, public_note, officer_note }`.
  - `GuildSnapshot { name: String, ranks: BTreeMap<u8,String>, motd: Option<String>, members: Vec<(u64, GuildMember)> }`.
  - `GameEvent::Guild(Arc<GuildSnapshot>)`.
  - `game::data::{area_name(coa: bool, expansion, id) -> &'static str, achievement_name(id) -> Option<&'static str>, race_name(u32) -> &'static str, gender_name(u8) -> &'static str}`.

- [ ] **Step 1: Write the failing tests**
  - `guild_query_reads_name_and_ten_ranks`: a hand-built `SMSG_GUILD_QUERY` body (`u32` id, `"Forge\0"`, 10 rank cstrings with two empty) → name `"Forge"` and 8 ranks.
  - `roster_tbc_layout`: two members, one offline with `lastLogoff` 1.5. Layout per `[A2]` TBC/WotLK: ranks `skip 8+48`, extra `skip 1` after class. Expect the MOTD, both members, the offline one with 1.5 days and its notes.
  - `areas_and_achievements_resolve`: CoA area id from `data/coa_areas.csv` (pick the first row) → its name; unknown → `"Unknown Zone"`; a name containing a comma keeps it; `achievement_name` of the first CSV row.
  - `race_and_gender_names`: 10 → `"Blood Elf"`, 0x16 → `"Worgen"`, 99 → `"Unknown"`, gender 1 → `"Female"`.
  - `channel_id_uses_the_first_word`: `"General - Stormwind"` → 1.
- [ ] **Step 2: Run** `cargo test --test game_guild`. Expected: FAIL (unresolved imports).
- [ ] **Step 3: Implement**
  - Embed the CSVs with `include_str!` and parse them once (`std::sync::LazyLock<HashMap>`).
  - Session:
    - On `InWorld` with a guild, send `CMSG_GUILD_QUERY` (`[A1]`) before the first roster request.
    - Handle `SMSG_GUILD_QUERY` and `SMSG_GUILD_ROSTER`; emit `GameEvent::Guild` after every roster answer.
    - Add a `last_roster_request: Instant` guard: the timer sends only if 60 s have passed `[A2]`. `request_roster()` stamps it.
    - Cap the name cache at 10 000 entries; fix `channel_id`.
- [ ] **Step 4: Run** `cargo test`. Expected: all pass.
- [ ] **Step 5: Commit** `Parse the guild query and roster, load the area and achievement tables`.

### Task 2: Components V2 cards

**Files:**
- Create: `src/discord/cards.rs`, `tests/discord_cards.rs`
- Modify: `src/discord/mod.rs` (`DiscordCommand::Cards`), `src/discord/send.rs`

**Interfaces:**
- Consumes: `GuildMember`, `data::*` (Task 1).
- Produces:
  - `cards::{Card, event(color: u32, text: &str) -> Card, achievement(text, url: Option<&str>) -> Card, online_player(&WhoEntry, icon: Option<&str>) -> Card, offline_member(&GuildMember, class, zone, guild: &str, icon) -> Card, online_member(&GuildMember, class, zone, guild, icon) -> Card, not_found(name) -> Card, guild_online(guild: &str, lines: &[String]) -> Vec<Card>, last_seen(days: f32) -> String, esc(&str) -> String}`.
  - `pub type Card = twilight_model::channel::message::Component` (a Container).
  - `DiscordCommand::Cards { channel_id: u64, cards: Vec<Card> }`, posted one message per card with `MessageFlags::IS_COMPONENTS_V2` and users-only mentions.
  - `WhoEntry { name, guild, level: u32, class: String, race: String, zone: String }`, defined in `game::guild`.

- [ ] **Step 1: Write the failing tests**, asserting on the serialized JSON (`serde_json::to_value`). Texts are verbatim from `[B3]`.
  - `online_player_card`: accent 0x2ECC71; header `## Baesic\n<Forge>`; body ``**Level** 80  ·  **Class** Mage  ·  **Race** Human\n**Zone** Dalaran``; footer `-# 🟢 Online`; with an icon URL, the header sits in a Section with a Thumbnail accessory.
  - `offline_member_card`: accent 0x95A5A6; `**Last seen** 1 day, 12 hours, 0 minutes ago in Dalaran`; footer `-# ⚫ Offline`.
  - `last_seen_parts`: 0.0 → `0 minutes`; 1/1440 → `1 minute`; 2.5 → `2 days, 12 hours, 0 minutes`.
  - `not_found_card`: `No player named **A\_b** is currently playing.`, 0xE74C3C.
  - `online_list_is_chunked` (Review Focus 3): 80 lines of 60 chars → several containers, each TextDisplay ≤ 3500; `## Forge online` only in the first, `-# 80 guildies online` only in the last. With 0 lines: `Currently no guildies online.`
  - `esc_escapes_markdown`: `*_~`` ` `` are escaped, `|` is not.
- [ ] **Step 2: Run** `cargo test --test discord_cards`. Expected: FAIL.
- [ ] **Step 3: Implement** the builders and the `Cards` command (`create_message(channel).flags(IS_COMPONENTS_V2).components(&[card])`).
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Build Components V2 cards`.

### Task 3: Guild events, achievements, welcome whisper and hourly announcement

**Files:**
- Modify: `src/game/session.rs`, `src/game/chat.rs`, `src/game/events.rs`, `src/bridge/mod.rs`, `src/config/defaults.toml`
- Test: `tests/game_guild.rs`, `tests/bridge.rs`

**Interfaces:**
- Consumes: `GameEvent::Guild`, `cards::event`, `cards::achievement`, `DiscordCommand::Cards`.
- Produces:
  - `GameEvent::GuildEvent { kind: GuildEventKind, strings: Vec<String> }`, where `GuildEventKind` is one of `Promoted Demoted Motd Joined Left Removed Online Offline` with `fn config_key(self) -> &'static str`.
  - `GameEvent::Achievement { name: String, id: u32 }`.
  - `bridge::guild_text(kind, strings, format, time) -> String`.

- [ ] **Step 1: Write the failing tests**
  - `guild_event_parse`: `u8 0x03, u8 1, "Faust\0"` → Joined `["Faust"]`; unknown id → None.
  - `guild_text_replacements`, per `[A3]` step 4: Promoted `["A","B","Officer"]` with `[%user] has promoted [%target] to [%rank].` → `[A] has promoted [B] to [Officer].`; Removed `["Kicked","Kicker"]` → `%user`=Kicker, `%target`=Kicked.
  - `own_and_empty_events_are_ignored`: strings[0] equal to the character (any case), except MOTD; all-blank strings.
  - `event_posts_a_card_to_the_event_channel_or_guild_routes`: `guild.joined.channel = "events"` → a Cards action to the channel named `events`; otherwise to the WoW→Discord guild route channels `[B5]`; a disabled event → nothing.
  - `achievement_chat_carries_the_id`: a `CHAT_MSG_GUILD_ACHIEVEMENT` body with id 1234 after the text → `GameEvent::Achievement` once the roster knows the guid; an unknown guid is dropped `[A4]`.
  - `achievement_card_links_the_achievement`: text `Faust has earned the achievement [[Name]](url)!`, with a link button to the URL; posted to the guild routes; `ACHIEVEMENT_ANNOUNCEMENTS_ENABLED=0` → nothing.
  - `welcome_whisper_needs_bot_level`: Joined with the bot at level 9 and min_level 10 → no whisper (warning text per `[A9]`); at level 10 → `GameCommand::SendChat { tp: WHISPER, target: Some("Faust") }` with `%user` replaced.
  - `hourly_text_unescapes`: `\\'` handling exactly as in `[A8]`.
  - `snapshot_before_ready_is_applied_later` (Review Focus 1).
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement**
  - Session: `SMSG_GUILD_EVENT` (0x92) parse; after every known event, send an immediate roster request `[A3]` step 6.
  - Achievement id parse in `chat.rs`.
  - Welcome whisper in the session (it has the roster).
  - Hourly timer `[A8]`: first tick at world join, then every 3600 s, only in a guild.
  - Bridge: event cards with colour per kind (join/online 0x2ECC71, left/removed/offline 0x95A5A6, promoted 0x3498DB, demoted 0xE67E22, motd 0xF1C40F), notification channel map built on `Ready`, achievement card.
  - Drop the backticks from the default formats in `defaults.toml`.
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Post guild events and achievements as cards, send welcome whispers and the hourly announcement`.

### Task 4: Who lookup

**Files:**
- Create: `src/bridge/who.rs`, `tests/bridge_who.rs`
- Modify: `src/game/session.rs`, `src/game/guild.rs`, `src/game/events.rs`

**Interfaces:**
- Produces:
  - `GameCommand::Who { name: String }`; `GameEvent::WhoResult(Vec<WhoEntry>)`; `game::guild::parse_who_wotlk(&[u8]) -> Option<Vec<WhoEntry>>`.
  - `bridge::who::answer(request: &str, results: &[WhoEntry], roster: &GuildSnapshot, cfg) -> Vec<Card>`.
  - `bridge::who::Pending` (FIFO, cap 5, 10 s timeout) with `push(reply: Reply, name)`, `pop() -> Option<(Reply, String)>`, `expired(now) -> Vec<(Reply, String)>`.
  - `Reply` is an opaque token from Task 5 (`interaction token + app id`).

- [ ] **Step 1: Write the failing tests** (`[A6]`)
  - `who_request_layout`: the `CMSG_WHO` body for `"Faust"` is exactly `0u32, 100u32, "Faust\0", "\0", 0xFFFFFFFFu32 ×2, 0u32, 0u32`.
  - `who_response_parse`: 2 entries with gender byte → names, levels, class/race/zone names.
  - `exact_online_match_wins`: one online card.
  - `roster_exact_then_contains`: offline roster exact match → offline card(s). With empty results, a "contains" match gives at most 3 cards; nothing → the not-found card.
  - `online_roster_member_gets_online_card` (planning ruling).
  - `approximate_results_cap_at_three`.
  - `pending_is_fifo_and_times_out`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Look players up with /who and match them against the roster`.

### Task 5: Slash commands

**Files:**
- Create: `src/discord/commands.rs`, `tests/discord_commands.rs`
- Modify: `src/discord/mod.rs`, `src/bridge/mod.rs`, `src/main.rs`

**Interfaces:**
- Consumes: `who::answer`/`Pending`, `cards::guild_online`, the last `GuildSnapshot`.
- Produces:
  - `commands::definitions() -> Vec<twilight_model::application::command::Command>`: `who` (option `name`, string, optional, max 16, autocomplete), `online`, `gmotd`. Descriptions verbatim `[B2]`.
  - `DiscordEvent::Command(SlashCommand { token, app_id, guild: Option<u64>, channel_name, name, option: Option<String>, kind: Kind })`, where `Kind` is `Run | Autocomplete | Refresh`.
  - `DiscordCommand::Respond { token, app_id, reply: CommandReply }`, where `CommandReply` is one of `Ephemeral(String) | Defer | Followup(Vec<Card>) | FollowupText(String) | Choices(Vec<String>) | UpdateCards(Vec<Card>)`.
  - `bridge::Bridge::on_command(&SlashCommand) -> Vec<Action>`.

- [ ] **Step 1: Write the failing tests**
  - `definitions_match_scala`: names, descriptions, `max_length` 16, `autocomplete` on `name`.
  - `command_while_offline_is_ephemeral` (Review Focus 2): bridge not in world → `Ephemeral("Bot is not online.")` only.
  - `commands_outside_command_channels`: `enable_commands_channels = {"bot"}` with channel `general` → `Ephemeral("Commands are not enabled in this channel.")`; no guild → `Commands only work in a server.`
  - `who_with_name_defers_and_asks_wow`: `[Defer, Game(Who{name})]`, and the token is queued in `Pending`.
  - `online_replies_with_cards_and_a_refresh_button`: `[Defer, Followup(cards)]`; the last card has a button `custom_id = "online:refresh"`. Refresh → `UpdateCards`.
  - `gmotd_text_or_none`: MOTD set → `FollowupText` with `guild.motd.format`; none → `No guild message of the day is set.`
  - `autocomplete_from_roster`: prefix `fa` (any case) → up to 25 roster names, online first, then alphabetical.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement**
  - On each guild's `GuildCreate` (first time per process), call `set_guild_commands(guild, &definitions())`. It overwrites, which keeps the commands in sync. Log lines verbatim `[B2]`.
  - `InteractionCreate` → `DiscordEvent::Command`; `Respond` is executed in `run_commands`.
  - The main loop ticks once a second for the `Pending` timeouts (shared with Task 7).
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Answer /who, /online and /gmotd as slash commands`.

### Task 6: Presence count and role sync

**Files:**
- Create: `src/bridge/role_sync.rs`, `tests/bridge_role_sync.rs`
- Modify: `src/discord/mod.rs` (`Directory::members_with_roles`, `DiscordCommand::{AddRole, RemoveRole}`), `src/discord/directory.rs`, `src/bridge/mod.rs`

**Interfaces:**
- Produces:
  - `role_sync::plan(roster: &GuildSnapshot, members: &[(u64 /*user*/, String /*username*/, bool /*has role*/)], pattern: &fancy_regex::Regex) -> (Vec<u64> /*add*/, Vec<u64> /*remove*/)`.
  - `DiscordCommand::AddRole { guild_id, user_id, role_id }`, `RemoveRole { .. }`.
  - `Directory::guilds() -> Vec<u64>`, `Directory::role_members(guild, role) -> Option<Vec<(u64, String, bool)>>`, where `None` means the role is missing from that server.

- [ ] **Step 1: Write the failing tests**
  - `presence_counts_other_online_members`: 3 online including the bot → `Presence("2 guildies online")`; 2 → `1 guildie online`; only the bot → `0 guildies online`.
  - `role_sync_plan_is_minimal` (Review Focus 4): the note `@sven sven other` against members sven (no role), other (has role) and stale (has role) → add sven; remove stale; no duplicates.
  - `role_sync_matches_usernames_only`: the pattern from `[B7]`, a leading `@` stripped, compared lowercase.
  - `missing_role_skips_that_server`: two servers, the role missing in one → actions only for the other, plus the warning text `[B7]`.
  - `role_sync_disabled_or_no_role_id`: no actions.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement** the plan; the Add/Remove HTTP calls with log lines verbatim `[B7]`; presence from the bridge on `GameEvent::Guild`.
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Show the guild online count and sync the officer-note role`.

### Task 7: Details! report cards

**Files:**
- Create: `src/bridge/details.rs`, `tests/bridge_details.rs`
- Modify: `src/bridge/mod.rs`, `src/main.rs`

**Interfaces:**
- Produces:
  - `details::Collector` with `offer(key, sender, text, now) -> Offer`, where `Offer` is `Swallowed | Relay | FlushThenRelay(Report)`, and `due(now) -> Vec<Report>`.
  - `details::render(&Report) -> Vec<Card>`; `Report { key, sender, header, rows }`.
  - `Bridge::on_tick(now) -> Vec<Action>`.

- [ ] **Step 1: Write the failing tests** (regexes, emoji, colours and texts verbatim `[B4]`)
  - `header_starts_rows_append`: header + 3 rows → swallowed; due after 5000 ms of idle, not before.
  - `ordinary_line_flushes_the_report_first` (Review Focus 5).
  - `rows_cap_at_forty`.
  - `render_damage_report`: `Details!: Damage Done for Lich King [02:11]` with rows `1. Faust ...... 1.2M (45.1K, 30%)` → `## ⚔️ Damage Done`, `**Lich King**  ·  02:11`, `🥇 **Faust**  ·  **1.2M**  ·  45.1K  ·  30%`, accent 0xC0392B, footer `-# Details! report by Faust  ·  1 entry`.
  - `filtered_report_is_not_posted`.
  - `disabled_reports_relay_lines`: `DETAILS_REPORTS_ENABLED=0`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement**
  - The collector hooks into `wow_to_discord` after link/colour/emoji resolution and before tags and escaping `[B4]`.
  - On every 1 s tick, `on_tick` flushes due reports.
- [ ] **Step 4: Run** `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** `Post Details! reports as cards`.
