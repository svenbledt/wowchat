# WoWChat Rust rewrite — design

Date: 2026-12-20
Status: reviewed by a builder check, user decisions folded in; awaiting the user's approval

## Intent

Rewrite the WoWChat Discord ↔ WoW chat bridge (currently ~7,200 lines of Scala on the JVM, JDA 6.7,
Netty) in Rust, with full feature parity, deployed the same way (Coolify building the repo's
`Dockerfile`, configured by environment variables). The user asked for:

- **all five game versions** (Vanilla 1.12.1, TBC 2.4.3, WotLK 3.3.5a, Cataclysm 4.3.4, MoP 5.4.8,
  plus Conquest of Azeroth = 3.3.5a with extras) — approach B below;
- **the most modern Discord features** available;
- **optimization wherever possible** (memory, image size, start-up, CPU per message).

The production deployment today runs 3.3.5 / Conquest of Azeroth (CoA). Its container is limited
to 512 MB; the Rust build should run in ~20 MB and ship as a ~15 MB image.

## Goals

1. Behavioural parity with the Scala bot for every feature listed in "Feature inventory".
2. Same deployment contract: same environment variable names and meanings, same `/app/attestation`
   mount, same `docker-compose.yml` shape, works unchanged in Coolify.
3. Modern Discord surface (see "Discord features").
4. Small, fast, robust: static binary, no GC, bounded memory, automatic reconnects on both sides.

## Non-goals

- New game features beyond the inventory (no auction house, no calendar, no group invites).
- A web UI, database or HTTP API. (A health endpoint is allowed, see Deployment.)
- Keeping the Scala code working after cut-over. It stays in git history.
- Windows Warden. The Scala bot does not implement it either (Mac platform only on Warden realms).

## Anti-goals (a failure even if it compiles)

- Breaking the live CoA login (hardware ID trailer, client attestation). This must work first.
- Getting the bot account banned: any change to packet timing, keep-alives, or Warden answers must
  match what the Scala bot does today.
- Silently dropping chat: a message that cannot be delivered must be logged, never lost quietly.
- A config change that forces the user to re-enter every Coolify variable.

## Approaches considered

- **A. Port only 3.3.5 + CoA.** Half the work, everything production uses. Rejected by the user.
- **B. Full port of all five versions (chosen by the user).** Same reach as today. Versions without
  a test server get tests against packet fixtures only; the plan must say which versions were
  verified live.
- **C. Rust Discord side, Scala game side.** Keeps the JVM, so loses the main gain. Dropped.

## Architecture

One Rust binary, `wowchat`, on Tokio (multi-thread runtime, 2 worker threads — the load is tiny,
more threads only cost memory).

```
            ┌──────────── config (env + optional file) ───────────┐
            │                                                     │
  realm ──► game session task ──► events (mpsc) ──► bridge ──► discord task (twilight)
 (SRP6)      (per expansion codec)  ◄── commands (mpsc) ◄──┘        gateway + http + webhooks
```

- **Tasks communicate by channels, never shared mutable state.** The game task owns the socket,
  crypto and roster; the Discord task owns the gateway shard and HTTP client; a bridge task does
  routing, formatting, filters, Details! collection. Read-mostly shared data (guild roster snapshot,
  guild name, online list) is published via `tokio::sync::watch` / `arc-swap`.
- **Expansion differences are a trait** (`Expansion`: opcodes, header crypt, packet readers/writers
  per message) with one impl per version, mirroring the Scala class hierarchy
  (`GamePacketHandler` → `TBC` → `WotLK` → `Cataclysm15595` → `MoP18414`). Shared logic is written
  once; an impl overrides only the packets that differ.
- **Packet I/O** uses `bytes::Bytes`/`BytesMut` with a `tokio_util::codec` Decoder/Encoder per
  expansion (header decrypt + length framing), zero-copy slicing for payloads.

### Crates (builder may substitute equivalents, but must justify)

| Need | Crate |
|---|---|
| async runtime, codecs | `tokio`, `tokio-util`, `bytes` |
| Discord | `twilight-gateway`, `twilight-http`, `twilight-model`, `twilight-cache-inmemory` (Components V2 supported; Serenity stable is not) |
| crypto | `sha1`, `sha2`, `hmac`, `md-5`, `num-bigint` (SRP6), own RC4 (tiny, matches existing `RC4.scala`), `flate2` (Warden module inflate) |
| text | `fancy-regex` for user-supplied patterns (filters, role-sync pattern use Java lookaround `(?=…)`, `(?<=…)`, so existing patterns keep working); `regex` for our own fixed patterns (Details!, links); `emojis` or a generated table for emoji ↔ alias |
| config | `serde`, `serde_json`/`toml`, env reading (see Config) |
| logging | `tracing`, `tracing-subscriber` (JSON optional) |
| errors | `thiserror` in libs, `anyhow` at the top |

## Feature inventory (parity checklist)

Source of truth is the Scala code; file references for the builder.

**Realm login** (`realm/*`): SRP6 logon challenge/proof, realm list, TBC+ variant
(`RealmPacketHandlerTBC`), CoA hardware ID trailer (`HardwareIdTrailer.scala`: unset → derived from
account, text → derived from text, `off` → plain challenge), slow retry when the login is refused
(`ReconnectDelay`, last commit).

**Game session** (`game/*`): auth challenge/response with per-version header crypt
(`GameHeaderCrypt*`), char enum + login of `WOW_CHARACTER`, keep-alive/ping executors (timings
copied exactly), guild roster refresh timer, guild query, join custom channels, name query with
per-GUID queuing of chat until the name is known (order preserved), invalidate player, chat parsing
for every chat type incl. addon-message skip, SMSG_NOTIFICATION, SMSG_SERVER_MESSAGE, SMSG_CHANNEL_NOTIFY,
SMSG_WHO, guild events (online, offline, promoted, demoted, joined, left, removed, motd), achievements,
Warden (`warden/*`, incl. MoP variant), CoA client attestation (`ClientAttestation.scala`: reads newest
file in the folder, answers challenges at login and at random times), logout on shutdown, reconnect
with back-off (`WoWChat.scala`).

**Discord** (`discord/*`, `commands/*`): channel routing by name or ID per config entry and direction,
WoW→Discord formatting (`%time %user %message %target`, markdown escaping, link resolution to item/
spell/quest/achievement URLs incl. `link_urls`, color-code stripping, emoji resolution, @tag resolution
with failure whisper), Discord→WoW (formatting, 255-byte split, dot-command whitelist with wildcards,
emoji → emoticon table, attachments as URLs, sanitize `|`), filters (global and per channel, regex),
guild notifications with per-event channel, achievement notifications, presence (guilds online count /
realm status), role sync from officer notes (regex, add + remove), welcome whisper (min level),
hourly guild announcement, `?who [name]`, `?online`, `?gmotd`, slash `/who /online /gmotd`,
Components V2 cards (who online/offline/not found, guild online list), Details! report cards
(`DetailsReports.scala`, 5 s idle flush, toggle `DETAILS_REPORTS_ENABLED`).

Static data: `achievements.csv`, `coa_areas.csv`, `pre_cata_areas.csv`, `post_cata_areas.csv`,
CoA class names (`GameResources.scala`). Embed in the binary (`include_str!` + parse once at
start into `HashMap`s, or build-time `phf`).

## Discord features (modern surface)

All of these are the builder's to implement as specified; items marked *(my call)* are proposals
the user may veto when reviewing this doc.

1. **Components V2 for everything the bot itself says** *(approved by the user)*: who/online/gmotd
   cards, Details! cards, guild events (one small accent-coloured card each), achievements (card
   with a link button to the achievement URL), login/disconnect notices. **The existing format
   settings stay in force**: a card's text is the configured format (`guild.<event>.format`,
   achievement format), so custom formats keep working; the card only adds colour and layout.
   Default formats lose their surrounding backticks (a code span inside a card looks wrong).
2. **Webhook relay for WoW→Discord chat** *(approved by the user)*: each relayed line is posted
   through a channel webhook (created/reused by the bot, needs Manage Webhooks) with the
   **character name as the display name** and a **class icon avatar**. Falls back to the bot-message
   format if the permission is missing (logged once as a warning). Env toggle
   `DISCORD_WEBHOOK_RELAY` (default on). In webhook mode the Discord format string shapes the text
   with `%user` and a leading `[%user]: ` / `[%user] ` removed so the name is not shown twice;
   in fallback mode the format applies unchanged.
   **Echo loop:** messages created by the bot's own webhooks (match `webhook_id` against the ids the
   bot created/reused) are ignored on the Discord→WoW path, as the bot's own messages are today.
   **Permission:** the user is admin on the production Discord server and grants the bot Manage
   Webhooks before cut-over; without it production runs in fallback mode.
   **Class icons (user's instruction: take them from the client).** Source:
   `D:\WoW\CDN-3.3.5a\content\loose\Data\patch-I.MPQ`, files `Interface/icons/classicon128_<class>.blp`
   (128 px, every standard and CoA class: barbarian … witchhunter) — fall back to
   `classicon_<class>.blp` where a 128 variant is missing. A one-off tool `tools/extract-icons`
   (Rust bin or script; MPQ read + BLP→PNG) writes `assets/class-icons/<class>.png`, committed.
   Discord needs a **public URL** for a per-message webhook avatar (an uploaded avatar would need
   one webhook per class, and CoA has more classes than the 15-webhooks-per-channel limit), so
   avatars are served from the public GitHub repo:
   `https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/<class>.png`,
   overridable with `CLASS_ICON_BASE_URL`. Mapping class id → icon file lives next to the class-name
   table (standard ids 1–11 and the CoA table in `GameResources.scala`). Unknown class → bot avatar.
   The same icons are used as `Thumbnail` accessories in who/online cards.
3. **Slash commands**: `/who name` with **autocomplete** from the guild roster, `/online` with a
   **Refresh button**, `/gmotd`; registered per server on first connect (as today) and kept in sync.
   Responses go through deferred interactions so the WoW round-trip never times out.
   Text commands `?who ?online ?gmotd` are **not** ported (user, 2026-12-20): slash commands only.
4. **Replies**: a Discord reply to a relayed WoW message is sent to WoW as `@Name message`
   *(my call)*.
5. **Presence**: custom status with guildies online / realm state (as today).
6. **Allowed mentions** locked down: relayed chat can never ping `@everyone`/roles.

## Optimization requirements

- Release profile: `opt-level=3`, `lto="fat"`, `codegen-units=1`, `strip=true`, `panic="abort"`
  only if every task boundary is fine with it (otherwise keep unwind and catch at task level).
- Static musl binary; runtime image `scratch` or `distroless/static` + CA certificates. Target image
  ≤ 20 MB, RSS ≤ 40 MB idle with a 500-member roster (measured 35 MB on CoA, 2026-12-20).
- Gateway: request only needed intents; twilight cache limited to guilds, channels, members, roles.
- No per-message regex compilation; all regexes compiled once. Formatting writes into reused buffers.
- Bounded channels between tasks; Details! buffer and name-query queue capped (as today: 40 rows).
- Allocator: default musl malloc is slow — use `mimalloc`.

## Config

**Environment variables are the contract** and keep their exact names and meaning (all listed in
`docker-compose.yml`, `Dockerfile`, `README.md`, `wowchat.conf`). Defaults identical to the Scala
`wowchat.conf` + `Config.scala` defaults.

The Scala bot also reads a HOCON `wowchat.conf` (optionally mounted). **Proposed** *(my call)*:
replace it with a `wowchat.toml` of the same structure, built-in defaults compiled in, env vars
override. HOCON is not carried over (no maintained Rust parser). Production uses env vars only, so
nothing changes there; a mounted custom `wowchat.conf` would need converting — the README gets a
conversion note.

## Deployment

- `Dockerfile` multi-stage: `rust:1-alpine` (or cargo-chef for layer caching) → `scratch`.
- Same `docker-compose.yml` variables and volumes; memory limit lowered to 64M / reservation 32M.
- Optional tiny health check: the binary supports `wowchat --healthcheck` (exits 0 if the process's
  last game heartbeat is recent, read from a file in `/tmp`), wired as Docker `HEALTHCHECK`.
- Graceful shutdown on SIGTERM: send logout to WoW, close the gateway, exit within 5 s (Coolify
  stops containers with SIGTERM).

## Project layout and AI-development guidance

The user wants a **clean project**: the branch holds only the Rust project, with rules and
guidance for AI-assisted development, modelled on `F:\WorkDir\trojan_discordlogs`.

- Branch `rust-rewrite`, cut from `master` so history and the later merge stay simple. Its first
  commit deletes the Scala/Maven tree (`pom.xml`, `src/main/scala`, `src/main/assembly`, run
  scripts, logback); static data CSVs move to `data/`. The Scala code remains in master's history.
- Root `Cargo.toml` (single crate; split into a workspace only if compile times demand it),
  `src/`, `tests/`, `data/`, `Dockerfile`, `docker-compose.yml`, `README.md`, `CHANGELOG`.
- `CLAUDE.md` (and `AGENTS.md` as a copy or pointer): project overview, module map, common
  commands (`cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`, docker build), gotchas
  (live-server testing rules, never commit the attestation file, packet timing must match the
  Scala bot), coding rules (no `unwrap` outside tests, errors via `thiserror`/`anyhow`, comments
  state only the non-obvious why).
- **Comment budget hook**, ported from `trojan_discordlogs/tools/comment_budget*.mjs`:
  `tools/comment_budget.mjs` (longest consecutive comment run per file, limit 2, file header at
  line 1 exempt, counts `//`, `///`, `//!` lines and `/* */` blocks in `.rs`; excludes `target/`)
  and `tools/comment_budget_hook.mjs`, wired in `.claude/settings.json` as a `PostToolUse`
  `Write|Edit` hook exactly as there. Longer reasoning goes in a dated `docs/` page with a
  one-line pointer.
- No hosted CI (user: GitHub Actions minutes are needed elsewhere). `tools/check.ps1` runs fmt check, clippy `-D warnings`, tests, comment-budget sweep,
  and optionally the docker build, locally in a visible window.
- `rustfmt.toml`, `clippy.toml` / `[lints]` table in `Cargo.toml`, `.gitignore`, `.dockerignore`,
  `.gitattributes` (LF line endings).

## Rollout

1. Build on `rust-rewrite` as above.
2. Verify live on the CoA realm with the user's **second CoA account**, whose character is an
   **officer** in the guild, in a **second Coolify app**, against a **separate test bot
   application** posting to **private test channels on the main Discord server** (the user is now
   admin there), so the production bot and channels keep running untouched.
   With officer rank, everything is testable live: officer chat, officer notes and role sync
   (using a test role), guild events, roster, who/online, achievements, Details!, MOTD, whispers.
   Role sync tests use a dedicated test role, never the production role.
3. **Merge gate (user's decision): CoA passes live.** Vanilla, TBC, Cata and MoP ship in the same
   merge, tested against fixtures only and marked so in README and the final report.
4. Before cut-over the user (now admin) grants the production bot Manage Webhooks
   (else fallback mode).
5. Cut over by merging; Coolify redeploys. Rollback = redeploy the previous master commit.

## Testing

- Unit tests per codec: for CoA/3.3.5, packets captured from the running Scala bot (its debug hex
  logs). For the other four versions no live captures exist: generate known-answer vectors by
  running the Scala encoders/decoders directly (a small throwaway Scala test harness), and
  round-trip them through the Rust readers/writers. *(builder's call, recorded)*
- The CoA attestation client file stays out of git and CI; attestation tests use a small synthetic
  file plus one manual run against the real file on the dev machine.
- SRP6, header crypt, RC4, Warden digests: known-answer tests computed with the Scala code.
- Formatting/link/emoji/Details! tests ported from behaviour of the Scala functions.
- Live: CoA (production realm, test account) — must pass. Other versions: live only where the user
  has an account; the final report lists each version as "live-verified" or "fixtures only".

## Working rule (user's instruction)

Every build and test run during implementation (cargo build/test/clippy, docker build) is launched
in a **visible terminal window** the user can watch, with output also written to a log file that
the agent reads for the result.

## Left to the builder

Module layout, naming, exact task/channel design inside the architecture above, error types,
webhook caching details, class icon source (Discord custom emoji or a CDN URL per class — pick one
and make it configurable), choice of `toml` vs `json` for the file format if a reason appears.
