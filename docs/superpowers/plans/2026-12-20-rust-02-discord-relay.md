# Rust rewrite, plan 2 of 5: Discord relay, webhooks, class icons — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Chat flows both ways between the configured WoW channels (guild, officer, system, custom channels) and Discord, with the Scala bot's formatting, links, emoji, tags, filters and dot-command rules. Player lines are posted through a channel webhook that shows the character name and class icon, or as plain bot messages when the bot can't use webhooks.

**Architecture:** Three tasks joined by bounded mpsc channels:
- The game supervisor from plan 1 is unchanged.
- A `discord` task (twilight gateway, HTTP and in-memory cache) turns gateway events into `DiscordEvent`s. It also executes `DiscordCommand`s strictly in order.
- A `bridge` task owns routing, formatting, filters, splitting and tag resolution. It reads Discord's members, roles, emojis and channels through a read-only `Directory` trait backed by the twilight cache.
- Pure text functions live in `bridge::text`, `bridge::links`, `bridge::emoji`, `bridge::tags` and `bridge::filters`. Each is tested against the Scala behaviour.

**Tech Stack:** plan 1's stack, plus:
- twilight-gateway / twilight-http / twilight-model / twilight-cache-inmemory 0.18, using rustls with ring (no aws-lc).
- fancy-regex 0.21 (Java-style lookaround in user filter patterns), emojis 0.9, chrono (clock only).
- Icon tool only: wow-mpq 0.8, wow-blp 0.8, image (png).

**Spec:** `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md` (sections "Feature inventory → Discord", "Discord features" 2, 4, 5 (realm part) and 6).

**Plan series:** 1 foundation + CoA login (done) · **2 Discord relay + webhooks + class icons (this)** · 3 guild features, cards, slash/text commands, Details!, role sync, guild presence, achievements · 4 Vanilla/TBC/Cata/MoP · 5 deployment and cut-over.

**Not in this plan:**
- `?who`/`?online`/`?gmotd`, slash commands, Components V2 cards, guild events, achievements, the Details! collector, role sync, the welcome whisper and the hourly announcement (all plan 3).
- Until plan 3, Details! lines are relayed line by line.
- Presence here only shows the realm state ("Connecting...", the realm name, "Login refused"); the guildies-online count comes in plan 3.

## Global Constraints

- Environment variable names and meanings are unchanged (`docker-compose.yml`, master's `wowchat.conf`). The only new ones are `DISCORD_WEBHOOK_RELAY` (default on) and `CLASS_ICON_BASE_URL`. Both are already in `ENV_MAP`.
- Behaviour matches the Scala code named in each task: `git show master:src/main/scala/wowchat/discord/Discord.scala` and `.../MessageResolver.scala`. A deliberate difference is a `Ruling:` in the ledger.
- No `unwrap()`/`expect()` outside tests and `main` start-up. Errors go through `thiserror` in modules and `anyhow` at the top.
- Comments state only the non-obvious why, at most 2 consecutive comment lines.
- Builds and tests run directly in the shell (no visible windows). `pwsh tools/check.ps1` is the gate before every commit that ends a task.
- **Live tests use only a separate test bot application posting into private test channels**, configured in a git-ignored `.env.test`. Never use the production `DISCORD_TOKEN` or production channel IDs from `.env`. In-game, use the test account (officer); the production game bot must be stopped while the test account is logged in only if both share an account (they don't).
- Relayed chat never pings `@everyone`, `@here` or roles: allowed mentions on every message the bot or its webhooks post are users only.
- A message that cannot be delivered (Discord not ready, HTTP error, WoW not in world) is logged at `error` with its text. It is never dropped silently.
- Strict order: posts to Discord are executed one at a time, in arrival order.

## Review Focus

1. **Discord reconnects (new `Ready`) while WoW is online.** Routes are rebuilt, not appended, so no line is posted twice. Test in Task 7: `second_ready_replaces_routes`.
2. **A Discord message with multi-byte text (umlauts, emoji) near 255 bytes.** It is split at a char boundary, every chunk sent to WoW is ≤ 255 bytes, and nothing panics. Test in Task 3: `wow_split_respects_utf8_and_255_bytes`.
3. **A configured channel name or ID that matches no Discord text channel.** It is logged once at `Ready` with the configured value, and the other channels still work. Test in Task 7: `unmatched_channel_is_reported`.
4. **The bot's webhook is deleted by an admin while running.** The next relay gets 404. The pool forgets the cached webhook and recreates it once, the message is delivered (or falls back to a bot message), and both steps are logged. Test in Task 6: `deleted_webhook_is_recreated_once`.
5. **WoW text containing `@everyone`, `<@&123>`, markdown or `|` link codes.** No role or everyone ping, markdown is escaped, link codes are resolved or stripped. Tests in Task 3 (`markdown_is_escaped`) and Task 6 (`relay_mentions_are_users_only`).

---

### Task 1: Game side — sender class, system messages, refused event, chat type bytes

**Files:**
- Modify: `src/game/events.rs`, `src/game/chat.rs`, `src/game/session.rs`, `src/supervisor.rs`
- Create: `src/game/classes.rs`
- Test: `tests/session.rs`, `tests/game_classes.rs`

**Interfaces:**
- Produces:
  - `ChatMessage.sender_class: Option<u8>`, filled with the name.
  - `pub fn chat::tp_for(t: ChatType) -> u8`, moved from the private `session::tp_of`.
  - `GameEvent::LoginRefused { reason: String }`, sent by the supervisor instead of `Disconnected` on the refused path.
  - `pub fn classes::class_name(class: u8, expansion: Expansion, coa: bool) -> &'static str`, using the Scala `Classes.valueOf` table: Monk only on MoP; ids 12–32 named only when `coa`; otherwise "Unknown".
- Behaviour:
  - `SMSG_SERVER_MESSAGE` becomes a system `ChatMessage`: u32 type, then a cstring. Types 1/2/4/5 give "Shutdown in {t}", "Restart in {t}", "Shutdown cancelled." and "Restart cancelled."; any other type gives the text.
  - `SMSG_NOTIFICATION` is logged at info as `Notification: {text}`.
  - `SMSG_CHANNEL_NOTIFY` logs the nine Scala notices, at their Scala levels and with their Scala texts (`GamePacketHandler.scala:681-707`).

- [ ] **Step 1: Write the failing tests**:
  - `name_query_fills_class`: the WotLK name-query fixture from `tests/session.rs`, with class byte 8. The emitted `ChatMessage` has `sender_class == Some(8)`.
  - `server_message_shutdown`: body `01 00 00 00` + `"5:00\0"` gives a system message with text `"Shutdown in 5:00"`.
  - `class_names`: `class_name(10, Wotlk, true) == "Unknown"`, `class_name(10, Mop, false) == "Monk"`, `class_name(15, Wotlk, true) == "Witch Hunter"`, `class_name(15, Wotlk, false) == "Unknown"`.
  - `refused_login_sends_login_refused`: drive `supervisor::refused` and expect `GameEvent::LoginRefused`.
- [ ] **Step 2: Run** `cargo test --test session --test game_classes --test supervisor`. Expected: FAIL (missing field and functions).
- [ ] **Step 3: Implement.** `names: HashMap<u64, (String, u8)>`; `NameQueue::resolve(guid, name, class)`.
- [ ] **Step 4: Run** the same command. Expected: PASS. Then run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** "Carry the sender's class; relay server messages; report refused logins".

### Task 2: Class icons from the client

**Files:**
- Create: `tools/extract-icons/Cargo.toml` (its own package with an empty `[workspace]` table, so it isn't part of the main build), `tools/extract-icons/src/main.rs`, `assets/class-icons/*.png`
- Modify: `src/game/classes.rs` (`icon_slug`), `.dockerignore` (add `assets`)
- Test: `tests/game_classes.rs`

**Interfaces:**
- Produces: `pub fn classes::icon_slug(class: u8, expansion: Expansion, coa: bool) -> Option<&'static str>`, giving the file stem under `assets/class-icons/`. It returns `None` wherever `class_name` says "Unknown".
- Tool usage: `cargo run --release --manifest-path tools/extract-icons/Cargo.toml -- <mpq> <out-dir>`.
  - It opens the MPQ read-only, lists `Interface\Icons\classicon128_*.blp` and `classicon_*.blp`, and writes `<out-dir>/<slug>.png` for each class.
  - The slug is the file name after `classicon128_`/`classicon_`, lower-cased.
  - The 128 px variant is preferred. Where none exists, the small one is used as is.
  - It prints one line per file written.

- [ ] **Step 1: List what the client has.** Run the tool's list mode (`-- --list <mpq>`) on `D:\WoW\CDN-3.3.5a\content\loose\Data\patch-I.MPQ`. Record the class-icon names in the ledger.
  - If a standard class is missing from patch-I, look it up in `common.MPQ`/`lichking.MPQ` (pass several MPQs; later ones win).
- [ ] **Step 2: Write the failing test** `every_class_has_an_icon`:
  - For `class` in 1..=11 (WotLK; and 10 on MoP) and 12..=32 (CoA), `icon_slug` is `Some(s)` exactly when `class_name != "Unknown"`.
  - `assets/class-icons/{s}.png` exists and starts with the PNG signature `89 50 4E 47 0D 0A 1A 0A`.
- [ ] **Step 3: Run** `cargo test --test game_classes every_class`. Expected: FAIL.
- [ ] **Step 4: Extract and map.** Run the tool into `assets/class-icons/`. Fill `icon_slug` from the names recorded in Step 1 (the CoA ids 12–32 in the Scala `coaClasses` order).
  - A CoA class with no icon in the client is a `Ruling:` (`None`, so the bot avatar is used).
  - `docs/2026-12-20-class-icons.md` notes the source MPQ, the file names and the date.
- [ ] **Step 5: Run** the test. Expected: PASS. Check the total size of `assets/class-icons` (expected < 1.5 MB) and run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 6: Commit** "Add class icons extracted from the 3.3.5a client" (PNGs, tool, mapping, doc).

### Task 3: Text formatting (pure functions)

**Files:**
- Create: `src/bridge/mod.rs` (module declarations only in this task), `src/bridge/text.rs`, `src/bridge/links.rs`
- Modify: `src/lib.rs` (`pub mod bridge;`), `Cargo.toml` (`chrono` with `default-features = false, features = ["clock"]`)
- Test: `tests/bridge_text.rs`

**Interfaces (all `pub`, in `bridge::text` unless noted):**
- `fn apply_format(format: &str, time: &str, user: &str, message: &str, target: &str) -> String`: replaces `%time`, `%user`, `%message`, `%target` in Scala order.
- `fn now_hms() -> String`: local time `HH:MM:SS`.
- `fn escape_markdown(s: &str) -> String`: escapes `` ` `` `*` `_` `~` with a backslash.
- `fn strip_color_coding(s: &str) -> String`: Scala's two passes, `\|c[0-9a-fA-F]{8}(.*?)\|r` → `$1`, then a lone `\|c[0-9a-fA-F]{8}` → `""`.
  - `Ruling:` the Scala `$` → `\$` escaping is not copied. Scala showed a literal `\$` outside colour codes, which Discord renders as `$` anyway.
- `fn split_for_discord(s: &str) -> Vec<String>`: at most 2000 **chars** per piece. Cut at the last space inside the window, which is dropped, or hard-cut when there is none (Scala `splitUpByLength`).
- `fn split_for_wow(format: &str, time: &str, name: &str, message: &str) -> Vec<String>`:
  - Budget = 255 **bytes** minus the formatted overhead (the format with an empty message).
  - Cut at the last space inside the budget, else at the last char boundary.
  - A result starting with `.` gets a leading space.
  - `Ruling:` bytes, not Scala's UTF-16 units, because the server limit is in bytes.
- `fn webhook_format(format: &str) -> String`: removes one leading `[%user]: ` or `[%user] `; everything else stays. `Ruling:` other `%user` occurrences are still filled in.
- `fn should_send_directly(message: &str, enabled: bool, whitelist: &HashSet<String>) -> bool`: Scala `shouldSendDirectly`.
  - The message starts with `.`, dot commands are enabled, and one of these holds: the whitelist is empty; it contains the lower-cased rest of the message; or a `*` entry's prefix (lower-cased) starts that rest.
- `links::LinkResolver::new(expansion: Expansion, item_database: Option<&str>, link_urls: &HashMap<String, String>)` and `fn resolve(&self, message: &str) -> String`:
  - The Scala regex tables per expansion: Vanilla, TBC, WotLK (also used for Cata) and MoP, compiled once.
  - Default sites: `http://classicdb.ch`, `http://tbc-twinhead.twinstar.cz`, `http://wotlk-twinhead.twinstar.cz`, `https://cata-twinhead.twinstar.cz/`, `http://mop-shoot.tauri.hu`.
  - URL = the `link_urls[type]` template with `{id}` filled in, else `{site}?{type}={id}`. Output `[[name]](url)`.

- [ ] **Step 1: Write the failing tests** (exact values):
  - `apply_format("[%user]: %message", "12:00:00", "Baesic", "hi", "")` gives `"[Baesic]: hi"`.
  - `markdown_is_escaped`: `"a_b*c`d~e"` gives `` "a\\_b\\*c\\`d\\~e" ``; `"@everyone"` is unchanged (mentions are handled in Task 6).
  - Colour codes: `"|cffff0000Red|r and |cff00ff00"` gives `"Red and "`.
  - Item link (WotLK, no templates): `"|cff1eff00|Hitem:2589:0:0:0:0:0:0:0:80|h[Linen Cloth]|h|r"` gives `"[[Linen Cloth]](http://wotlk-twinhead.twinstar.cz?item=2589)"`. With `link_urls{item: "https://coa-development.org/items/{id}"}` it gives `"[[Linen Cloth]](https://coa-development.org/items/2589)"`.
  - Trade link through links then colour: `"|cffffd000|Htrade:45357:450:450:23:0|h[Inscription]|h|r"` gives `"[[Inscription]](http://wotlk-twinhead.twinstar.cz?spell=45357)"`.
  - `webhook_format("[%user]: %message") == "%message"`, `webhook_format("[%user] %message") == "%message"`, and `webhook_format("%time %user: %message")` is unchanged.
  - `wow_split_respects_utf8_and_255_bytes`, with format `"[%user]: %message"` and name `"Bob"`:
    - `"a".repeat(300)` gives pieces of 248 and 52 `a`s.
    - `"ä".repeat(200)` gives 124 and 76 `ä`s.
    - Every formatted piece is ≤ 255 bytes.
  - Dot guard: `split_for_wow("%message", "", "Bob", ".server info") == [" .server info"]`.
  - `should_send_directly`:
    - Enabled with an empty whitelist: `".anything"` is true.
    - Whitelist `{"server info", "lookup *"}`: `".server info"` and `".lookup item x"` are true, `".gm on"` is false.
    - Disabled: false. Any message without a leading `.`: false.
  - `split_for_discord`: 2,500 chars of `"word "` gives two pieces, each ≤ 2,000 chars, neither starting with a space.
- [ ] **Step 2: Run** `cargo test --test bridge_text`. Expected: FAIL (module missing).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the test. Expected: PASS. Then run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** "Port the WoW/Discord text formatting".

### Task 4: Emoji, filters, tags (pure functions)

**Files:**
- Create: `src/bridge/emoji.rs`, `src/bridge/filters.rs`, `src/bridge/tags.rs`
- Modify: `Cargo.toml` (`fancy-regex = "0.21"`, `emojis = "0.9"`)
- Test: `tests/bridge_emoji_tags.rs`

**Interfaces:**
- `emoji::to_wow(message: &str) -> String`:
  1. Unicode emoji become `:shortcode:` (the first GitHub shortcode from `emojis`; skin-tone modifiers U+1F3FB–U+1F3FF removed; longest match wins).
  2. Then the Scala emoticon table from `Discord.scala:530-656` is applied. Where keys repeat, the later value wins (`:sleeping:` gives `Zzz`).
- `emoji::resolve_custom(message: &str, lookup: impl Fn(&str) -> Option<(u64, bool)>) -> String`:
  - Every `:name:` (name without `:` or whitespace) whose lower-cased name is a server emoji becomes `<:name:id>`, or `<a:name:id>` when animated.
  - `Ruling:` a simpler rule than Scala's lookbehind scan. Every occurrence is resolved, not just the first spelling.
- `filters::Filters::new(global: Option<&FiltersConfig>) -> Filters` and `fn matches(&self, local: Option<&FiltersConfig>, text: &str) -> bool`:
  - The local config wins over the global one (Scala `shouldFilter`).
  - A pattern matches the whole text (Java `String.matches`), so each is compiled once as `^(?:pat)$` with fancy-regex.
  - An invalid pattern is logged at `error` once at start and skipped.
  - Compiled patterns are cached per config by pointer address, so no regex is compiled per message.
- `tags::resolve(message: &str, members: &[(String, u64)], usernames: &[(String, u64)], roles: &[(String, u64)]) -> (String, Vec<String>)`:
  - Returns the text plus the error messages. This is Scala `resolveTags`/`resolveTagMatcher`:
    - Regexes `"@(.+?)"`, then `@([\w.]+)`.
    - Search groups: display names, then usernames, then roles (giving `&id`).
    - Rules: `here` never matches; an exact match is preferred, then a whole-word match; one match gives `<@id>`; 2–4 matches give the "multiple" error; 5 or more give the "too many" error.
  - `Ruling:` usernames are bare (`trojan_`), not `name#discriminator`, since Discord's 2023 username change.

- [ ] **Step 1: Write the failing tests:**
  - `to_wow("👍🏽 ❤️ 😄") == "+1 <3 :D"`.
  - `resolve_custom("gg :pepe: and :PEPE: :nope:", |n| (n == "pepe").then_some((77, false))) == "gg <:pepe:77> and <:PEPE:77> :nope:"`.
  - Filters, with the default patterns from master's `wowchat.conf` lines 256-259:
    - `"Selling GOLD and LEVEL boosts, any ITEM"` is filtered, `">> join <<"` is filtered, `"hello"` is not.
    - A local `FiltersConfig { enabled: false, .. }` disables the global ones.
    - An invalid pattern `"(["` is skipped without a panic.
  - Tags, with members `[("Trojan",1),("Troll Lord",2)]`, usernames `[("trojan_",1),("trolllord",2)]` and roles `[("Officers",9)]`:
    - `"@Trojan hi"` gives `("<@1> hi", [])`.
    - `"\"@Troll Lord\" hey"` gives `("<@2> hey", [])`.
    - `"@Officers"` gives `("<@&9>", [])`.
    - `"@here"` is unchanged with no errors.
    - `"@tro"` is unchanged, with the error `"Your tag @tro matches multiple channel members: Trojan, Troll Lord, trojan_, trolllord. Be more specific in your tag!"`.
- [ ] **Step 2: Run** `cargo test --test bridge_emoji_tags`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the test. Expected: PASS. Then run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** "Port emoji conversion, filters and tag resolution".

### Task 5: Discord connection

**Files:**
- Create: `src/discord/mod.rs`, `src/discord/incoming.rs`, `src/discord/directory.rs`
- Modify: `src/lib.rs`, `Cargo.toml`, `src/main.rs` (install the rustls ring provider at start)
- Test: `tests/discord_incoming.rs` (twilight `Message` built from JSON fixtures under `tests/fixtures/discord/`)

**Dependencies:**
- `twilight-gateway = { version = "0.18", default-features = false, features = ["rustls-webpki-roots", "twilight-http", "zlib"] }`
- `twilight-http = { version = "0.18", default-features = false, features = ["rustls-webpki-roots", "decompression"] }`
- `twilight-model = "0.18"`, and `twilight-cache-inmemory = "0.18"` (add its permission-calculator feature if it exists under that name in 0.18)
- `rustls = { version = "0.23", default-features = false, features = ["ring", "std", "tls12"] }`
- **Check:** `cargo tree -i aws-lc-rs` prints nothing, and the Docker build still passes. If a twilight feature pulls aws-lc anyway, that's a `Ruling:` (add `cmake` and `clang` to the build stage).

**Interfaces:**
- `pub enum DiscordEvent { Ready, Message(IncomingMessage), Disconnected }`. `Ready` is sent on every gateway `Ready`, after the guilds are cached (the first `GuildCreate` for every guild in `Ready`).
- `pub struct IncomingMessage { channel_id: u64, channel_name: String, author_name: String, text: String, attachments: Vec<String>, reply_to: Option<String> }`:
  - `author_name` is the effective name: nick, else global name, else username.
  - `text` is the content-display form.
  - `reply_to` is the referenced message's author name when that message came from one of our webhooks (Task 6 sets the webhook ids).
- `pub enum DiscordCommand { Post { channel_id: u64, text: String }, Relay { channel_id: u64, username: String, avatar_url: Option<String>, text: String }, Presence(String) }`.
- `pub trait Directory: Send + Sync`, which `discord::directory::CacheDirectory` implements over `Arc<InMemoryCache>`:
  - `fn text_channels(&self) -> Vec<(u64, String)>`
  - `fn channel_members(&self, channel_id: u64) -> (Vec<(String, u64)>, Vec<(String, u64)>)`: display names and usernames of members who can view the channel, the bot itself left out. Without a permission calculator: all guild members, as a `Ruling:`.
  - `fn roles(&self) -> Vec<(String, u64)>`, without `@everyone`.
  - `fn emoji(&self, lower_name: &str) -> Option<(u64, bool)>`
  - `fn bot_avatar_url(&self) -> Option<String>`
- `pub fn incoming::to_incoming(msg: &Message, self_id: u64, own_webhooks: &HashSet<u64>, dir: &dyn Directory) -> Option<IncomingMessage>`. Messages are dropped when:
  - they come from the bot itself;
  - they have any `webhook_id` (`Ruling:` all webhooks, as Scala, which skipped member-less messages);
  - they have no guild or no member;
  - the channel isn't a guild text channel (threads too);
  - the kind isn't `Regular`/`Reply`.
- `pub fn incoming::content_display(raw: &str, dir: &dyn Directory, guild_members: impl Fn(u64) -> Option<String>) -> String`:
  - `<@id>`/`<@!id>` → `@name`, `<@&id>` → `@role`, `<#id>` → `#channel`, `<a:n:id>`/`<:n:id>` → `:n:`.
  - Unknown ids stay as they are.
- `pub async fn run_discord(token: String, events: mpsc::Sender<DiscordEvent>, commands: mpsc::Receiver<DiscordCommand>, shutdown: CancellationToken) -> anyhow::Result<()>`:
  - One shard, with intents `GUILDS | GUILD_MEMBERS | GUILD_MESSAGES | MESSAGE_CONTENT | GUILD_EXPRESSIONS`.
  - The cache holds guilds, channels, members, roles and emojis only.
  - Close code 4014 logs the Scala privileged-intents message (`Discord.scala:419`), 4004 logs "Discord token is invalid", and both return `Err` (`main` exits 1, as Scala `sys.exit(1)`).
  - Commands are executed sequentially. `Presence` sets a custom-status activity.
  - On shutdown the shard closes with a normal close frame and the function returns.
  - The directory is published through a `tokio::sync::watch::Sender<Option<Arc<dyn Directory>>>` passed in by `main` (signature: add `directory: watch::Sender<…>`).

- [ ] **Step 1: Write the failing tests** with JSON fixtures (a guild text-channel message, a reply, a webhook message, a bot-self message, a thread message):
  - `to_incoming` keeps only the plain and the reply message.
  - `content_display("<@1> hi <@&9> <#5> <:pepe:77>", …)` gives `"@Trojan hi @Officers #general :pepe:"`, using a fake `Directory` in the test file.
  - The attachment URLs of the fixture end up in `attachments`.
- [ ] **Step 2: Run** `cargo test --test discord_incoming`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the test. Expected: PASS. Then run `pwsh tools/check.ps1 -Docker`. Expected: `EXIT 0`, and `cargo tree -i aws-lc-rs` is empty.
- [ ] **Step 5: Commit** "Connect to Discord with twilight".

### Task 6: Webhooks and sending

**Files:**
- Create: `src/discord/webhooks.rs`, `src/discord/send.rs`
- Modify: `src/discord/mod.rs` (the command loop uses them)
- Test: `tests/discord_webhooks.rs`

**Interfaces:**
- `#[async_trait]`-free trait (native async fn in traits, edition 2024): `pub trait WebhookApi { async fn list(&self, channel: u64) -> Result<Vec<Hook>, ApiError>; async fn create(&self, channel: u64, name: &str) -> Result<Hook, ApiError>; async fn execute(&self, hook: &Hook, username: &str, avatar_url: Option<&str>, text: &str) -> Result<(), ApiError>; }`
  - `Hook { id: u64, token: String, owner_id: Option<u64> }`.
  - `ApiError { Forbidden, NotFound, Other(String) }`.
  - Implemented for `twilight_http::Client`; a fake implements it in the tests.
- `pub struct WebhookPool { … }` with `pub fn new(self_id: u64) -> Self`, `pub fn own_ids(&self) -> &HashSet<u64>` and `pub async fn relay(&mut self, api: &impl WebhookApi, channel: u64, username: &str, avatar_url: Option<&str>, text: &str) -> RelayOutcome`, where `RelayOutcome { Sent, Fallback }`. Behaviour:
  - **Reuse:** the first relay in a channel lists its webhooks and reuses one named `WoWChat` whose `owner_id == self_id`. If there is none, it creates `WoWChat`. The result is cached.
  - **Forbidden:** on list or create, the channel is marked as fallback and a `warn` is logged once per channel ("Missing Manage Webhooks in #channel; posting as the bot"). The call returns `Fallback`, and so do later relays to that channel.
  - **Gone:** `NotFound` on execute drops the cached hook, recreates it once and executes again. On a second failure it returns `Fallback`.
- `pub fn send::relay_mentions() -> AllowedMentions`: `parse = [Users]`, no roles, no everyone. Every `Post` and `Relay` uses it.
- `send::post` splits with `bridge::text::split_for_discord`. Each HTTP error is logged at `error` as `Discord post to {channel} failed: {err}: {text}`.

- [ ] **Step 1: Write the failing tests** against a fake `WebhookApi` that records calls:
  - `reuses_own_webhook`: `list` returns one foreign `WoWChat` and one own. Execute uses the own one; `create` is never called.
  - `creates_when_missing`.
  - `forbidden_falls_back_and_warns_once`: two relays, one warning, both `Fallback`.
  - `deleted_webhook_is_recreated_once`: execute gives `NotFound`, then a create, then a successful execute: `Sent`. A second `NotFound` gives `Fallback`.
  - `own_ids_contains_created_hook`.
  - `relay_mentions_are_users_only`: the serialized `AllowedMentions` is `{"parse":["users"]}` (check against twilight's serde output).
- [ ] **Step 2: Run** `cargo test --test discord_webhooks`. Expected: FAIL.
- [ ] **Step 3: Implement.** The command loop turns `Relay` into `pool.relay(...)`; on `Fallback` it posts `fallback_text` as a bot message.
  - `Relay` gains `fallback_text: String`, built by the bridge with the configured format (Spec 2).
- [ ] **Step 4: Run** the test. Expected: PASS. Then run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** "Relay through channel webhooks with fallback to bot messages".

### Task 7: The bridge and the wiring in main

**Files:**
- Modify: `src/bridge/mod.rs`, `src/main.rs`, `docker-compose.yml` (add `DISCORD_WEBHOOK_RELAY=${DISCORD_WEBHOOK_RELAY:-1}` and `CLASS_ICON_BASE_URL=${CLASS_ICON_BASE_URL:-}` with one comment line each), `.gitignore` (`.env.*`), `CLAUDE.md` (module map: `bridge`, `discord`)
- Test: `tests/bridge.rs` (fake `Directory`)

**Interfaces:**
- `pub struct Routes`, built by `pub fn Routes::build(cfg: &Config, channels: &[(u64, String)]) -> (Routes, Vec<String>)`. The `Vec<String>` holds the unmatched configured channel values.
  - A config entry matches a Discord channel by case-insensitive name or by exact ID string.
  - WoW→Discord key: `(chat::tp_for(tp), wow.channel lower-cased)`. Discord→WoW key: channel id.
  - The direction is respected (Scala `onStatusChange`).
- `pub enum Action { Discord(DiscordCommand), Game(GameCommand) }`.
- `pub struct Bridge { … }` with:
  - `pub fn new(cfg: Arc<Config>) -> Self`
  - `pub fn on_ready(&mut self, dir: Arc<dyn Directory>) -> Vec<String>`: replaces the routes and returns the unmatched values.
  - `pub fn on_game(&mut self, e: &GameEvent) -> Vec<Action>`
  - `pub fn on_discord(&mut self, m: &IncomingMessage) -> Vec<Action>`
- WoW→Discord (`Discord.scala:218-260`), for each routed channel:
  1. Resolve links, then strip colour codes, then resolve custom emoji.
  2. If there is a sender, resolve tags. Then escape markdown.
  3. Player lines with `webhook_relay` on become `Relay` with:
     - username = sender;
     - avatar = `{base}{slug}.png` from `icon_slug(sender_class)` (base gets a trailing `/`), else `dir.bot_avatar_url()`;
     - text = `apply_format(webhook_format(fmt), …)`;
     - `fallback_text` = `apply_format(fmt, …)`.
  4. Everything else becomes `Post` with `apply_format(fmt, …)`.
  5. The filters are checked on the fallback/plain text. A filtered line is logged `FILTERED WoW->Discord(name) text`; every other line is logged `WoW->Discord(name) text`.
  6. With `enable_tag_failed_notifications`, each tag error becomes a whisper `GameCommand::SendChat { tp: WHISPER, text, target: Some(sender) }` plus a `Post` into the channel.
- Discord→WoW (`Discord.scala:424-491`):
  1. Name = `author_name` with `|` → `||`.
  2. Text = `emoji::to_wow(text)`, then the attachments joined with spaces (empty parts dropped). With `reply_to`, `@{name} ` is put in front.
  3. An empty result logs the Scala MESSAGE CONTENT INTENT error, and nothing is sent.
  4. Pieces = the whole text when `should_send_directly`, else `split_for_wow(wow.format, …)`.
  5. Each piece is checked with the WoW-side filters and becomes `SendChat { tp: tp_for(wow.tp), text, target: wow.channel }`.
  6. Not in world: `error` "Cannot send message! Not connected to WoW!" with the text, and no action.
- Game events:
  - `Connected{realm}` stores the realm name.
  - `InWorld` gives `Presence(realm)`.
  - `Disconnected` gives `Presence("Connecting...")`. If the bot was in world, a system line "Disconnected from server!" is also routed like any system message (`GamePacketHandler.scala:66`).
  - `LoginRefused` gives `Presence("Login refused")`.
- Discord not ready: WoW lines are logged at `error` "Discord not connected, dropped: {text}".
- `main.rs`:
  - New flag `--env-file <path>` (default `.env`).
  - Order: start `run_discord`, wait for the first `DiscordEvent::Ready`, then start the supervisor (Scala starts WoW after Discord connects), then run the bridge loop.
  - SIGTERM cancels the token. Main waits up to 5 s for the supervisor (logout) and the shard close.

- [ ] **Step 1: Write the failing tests** with a fake `Directory` (channels `(10,"guild-chat")`, `(11,"officers")`) and a config whose guild channel is `"guild-chat"` and officer channel is `"11"`:
  - `routes_match_name_and_id`.
  - `unmatched_channel_is_reported`: a config channel `"nope"` is returned.
  - `second_ready_replaces_routes`: two `on_ready` calls, then one guild line gives exactly one action.
  - `guild_line_relays_with_icon`: a guild `ChatMessage` from "Baesic", class 8, text "hi" gives `Relay { username: "Baesic", avatar_url: Some("https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/<mage-slug>.png"), text: "hi", fallback_text: "[Baesic]: hi" }`.
  - `system_line_posts`: a system line "Welcome" gives `Post { text: "[SYSTEM]: Welcome" }` when `SYSTEM_MESSAGES_ENABLED=1`, and nothing otherwise.
  - `discord_line_to_guild`: an `IncomingMessage` in channel 10 from "Trojan" with "hello" gives `SendChat { tp: 4, text: "[Trojan]: hello", target: None }` after `InWorld`, and no action before it.
  - `reply_prefixes_name`: `reply_to: Some("Baesic")` gives text `"[Trojan]: @Baesic hello"`.
  - `pipe_in_name_is_doubled`: author `"A|B"` gives `"[A||B]: x"`.
  - `filtered_line_is_not_sent`.
  - `tag_error_whispers_sender`.
  - `disconnect_after_world_posts_system_line`.
- [ ] **Step 2: Run** `cargo test --test bridge`. Expected: FAIL.
- [ ] **Step 3: Implement** the bridge and the wiring.
- [ ] **Step 4: Run** the test. Expected: PASS. Then run `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** "Bridge WoW and Discord chat".

### Task 8: Live check with the test bot

**Precondition (from the user):**
- A test bot application, invited to the main Discord server with the bot and applications.commands scopes and the three privileged intents enabled.
- Two private test channels.
- `.env.test`: a copy of `.env` with `DISCORD_TOKEN` (or `_BASE64`), `GUILD_CHAT_CHANNEL_ID` and `OFFICER_CHAT_CHANNEL_ID` replaced by the test values.
- Without these, stop and ask. Never fall back to `.env`'s Discord values.

- [ ] **Step 1: Run** `cargo run --release -- --env-file .env.test` with `CLASS_ICON_BASE_URL=https://raw.githubusercontent.com/svenbledt/wowchat/rust-rewrite/assets/class-icons/` (the icons are not on master until cut-over). Check:
  1. Guild and officer lines arrive in the test channels via webhook, with the character name and class icon.
  2. Discord→WoW guild and officer lines arrive in game, with the format applied.
  3. An item link shows as a markdown link.
  4. A reply to a relayed line arrives in game as `@Name …`.
  5. `@everyone` typed in game does not ping.
  6. Webhook messages are not echoed back to WoW.
  7. With Manage Webhooks denied on one test channel, lines arrive as `[Name]: text` bot messages, and the warning is logged once.
  8. Deleting the webhook mid-run: the next line still arrives.
  9. Ctrl-C: the logout is logged and the process exits within 5 s.
- [ ] **Step 2: Docker:**
  - Build and run the image with `--env-file .env.test` and the attestation folder mounted, for 10 min. Pass: RSS ≤ 30 MB and image ≤ 20 MB.
  - `docker stop` logs the logout and closes the gateway.
  - Remove the image with `docker rmi`. No builder prune.
- [ ] **Step 3: Ledger the results** (a pass or fail line per check) and commit any fixes. Each fix gets a failing test first.

---

## Done when

- `pwsh tools/check.ps1 -Docker` gives `EXIT 0` on `rust-rewrite`.
- The Task 8 checks pass live through the test bot. None of them is skipped without a ledgered reason.
- `CLAUDE.md`'s module map lists `bridge` and `discord`.
- `docker-compose.yml` documents `DISCORD_WEBHOOK_RELAY` and `CLASS_ICON_BASE_URL`.
