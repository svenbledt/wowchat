# Rust rewrite, plan 1 of 5: foundation and CoA login — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A clean `rust-rewrite` branch holding only a Rust project, with AI-development rules and the comment budget hook, that logs a character into a WotLK 3.3.5a / Conquest of Azeroth realm, stays online, logs every chat line it receives, and reconnects on its own — built and run in Docker.

**Architecture:** One Tokio binary. `realm` (SRP6 login, realm list) hands a `RealmSession` to `game` (header crypt, framing codec, auth, character login, keep-alive, Warden, CoA attestation), which emits `GameEvent`s on an mpsc channel. A `supervisor` owns reconnect timing and SIGTERM logout. Discord is **not** in this plan; events are only logged.

**Tech Stack:** Rust 1.99 (edition 2024), tokio, tokio-util codec, bytes, sha1, sha2, hmac, md-5, num-bigint, flate2, serde + toml, tracing, thiserror, anyhow, mimalloc. Node 24 for the comment budget hook.

**Spec:** `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md`

**Plan series:** 1 foundation + CoA login (this) · 2 Discord relay + webhooks + class icons · 3 guild features, cards, commands, Details!, role sync · 4 Vanilla/TBC/Cata/MoP · 5 deployment and cut-over.

## Global Constraints

- Environment variable names and meanings are unchanged (`docker-compose.yml`, `Dockerfile`, `wowchat.conf` on master are the reference).
- Packet layouts, timings (ping, keep-alive, roster refresh) and Warden answers match the Scala bot byte for byte; the Scala file and lines named in each task are the source of truth.
- No `unwrap()`/`expect()` outside tests and `main` start-up; errors via `thiserror` (modules) and `anyhow` (top level).
- Comments state only the non-obvious why; the hook allows at most 2 consecutive comment lines (file header at line 1 exempt).
- The CoA attestation client file is never committed, never copied into the image, never read in CI.
- **Every build and test run is launched in a visible terminal window** via `tools/run-visible.ps1` (Task 1); the agent reads the log for the result.
- Live tests use the user's **second CoA account** (officer in the guild), never the production bot account; from plan 2 on they post only through a separate test bot application into private test channels on the main Discord server, never into the production channels.

## Review Focus

1. Realm refuses the login (wrong password, banned, version invalid) → bot does not hammer the server: refused results back off `min(60 << min(n-1,5), 1800)` s; plain disconnects retry after 10 s. Test in Task 7.
2. A packet whose header announces a size > 0x7FFF (large header byte) arrives split across TCP reads → framed correctly, never desynchronises. Test in Task 6.
3. `WOW_ATTESTATION_BUILD` points to an empty folder or unreadable file → logged once at start, session continues until the server enforces the check (no panic). Test in Task 6.
4. Config with an unset optional variable that HOCON's `${?VAR}` would have skipped (e.g. `WOW_HARDWARE_ID=""` from compose's `${WOW_HARDWARE_ID:-}`) → treated as unset, not as the empty string. Test in Task 3.
5. SIGTERM during login or while online → logout packet sent if in world, process exits within 5 s. Test in Task 7.

---

### Task 1: Clean branch, project skeleton, AI rules, comment budget hook

**Files:**
- Delete on the branch: `pom.xml`, `src/main/` (whole Scala tree incl. resources), `CHANGELOG` (re-created), `images/`
- Move: `src/main/resources/{achievements,coa_areas,pre_cata_areas,post_cata_areas}.csv` → `data/`
- Create: `Cargo.toml`, `rust-toolchain.toml`, `rustfmt.toml`, `src/main.rs`, `src/lib.rs`, `.gitignore`, `.gitattributes`, `.dockerignore`
- Create: `CLAUDE.md`, `AGENTS.md`, `.claude/settings.json`
- Create: `tools/comment_budget.mjs`, `tools/comment_budget_hook.mjs`, `tools/comment_budget.test.mjs`, `tools/run-visible.ps1`
- Create: `.github/workflows/ci.yml`
- Keep: `docs/`, `docker-compose.yml`, `Dockerfile` (replaced in Task 8), `README.md` (rewritten in plan 5), `LICENSE`

**Interfaces:**
- Produces: `tools/run-visible.ps1 -Name <log-name> -Command "<cmd>"` — opens a new visible `pwsh` window running `<cmd>` in the repo root, tees all output to `logs/<log-name>.log`, and as the last line writes `EXIT <code>`; the window stays open (`-NoExit`). The agent waits until the log's last line starts with `EXIT ` and reads the code.
- Produces: `node tools/comment_budget.mjs` (sweep, exit 1 on violation) and the PostToolUse hook.

- [ ] **Step 1: Create the branch from master**

```bash
git switch master && git pull --ff-only && git switch -c rust-rewrite
```

- [ ] **Step 2: Remove the Scala tree, move the data files, add the skeleton**

`git rm -r pom.xml src/main/scala src/main/assembly src/main/resources/{logback.xml,run.bat,run.sh,wowchat.conf} images CHANGELOG`, `git mv` the four CSVs to `data/`. `Cargo.toml`: package `wowchat`, edition 2024, `[profile.release]` `opt-level=3`, `lto="fat"`, `codegen-units=1`, `strip=true`, `panic="unwind"`; `[lints.rust] unsafe_code="forbid"`; `[lints.clippy] unwrap_used="deny"`, `expect_used="warn"`, `pedantic` level `warn` priority -1. `rust-toolchain.toml` pins `1.99` with `rustfmt`, `clippy`, target `x86_64-unknown-linux-musl`. `.gitattributes`: `* text=auto eol=lf`. `.gitignore`: `/target`, `/logs`, `/attestation`, `*.exe`, `.env`. `src/main.rs` prints the version via `tracing` and exits 0.

- [ ] **Step 3: Port the comment budget tools for Rust**

Copy `F:\WorkDir\trojan_discordlogs\tools\comment_budget.mjs` and `comment_budget_hook.mjs`. Changes: `GLOBS = ['src/**/*.rs', 'tests/**/*.rs', 'tools/**/*.rs', 'tools/**/*.mjs']`; `EXCLUDE = /(^|\/)(target|node_modules)\//`; hook extension test `/\.(rs|mjs)$/`; `isComment` also matches `///` and `//!` (already covered by `^\s*\/\/`). `.claude/settings.json` identical to trojan_discordlogs' (PostToolUse `Write|Edit`, `node "$CLAUDE_PROJECT_DIR/tools/comment_budget_hook.mjs"`, timeout 15, statusMessage "Checking comment budget").

- [ ] **Step 4: Write the hook test**

`tools/comment_budget.test.mjs` using `node:test`:

```js
test('three comment lines after line 1 exceed the budget', () => {
  assert.deepEqual(longestRun('fn a() {}\n// x\n/// y\n//! z\nfn b() {}\n'), { max: 3, at: 2 });
});
test('file header at line 1 is exempt', () => {
  assert.equal(longestRun('//! a\n//! b\n//! c\nfn a() {}\n').max, 0);
});
test('a block comment counts every line it spans', () => {
  assert.equal(longestRun('fn a() {}\n/* a\n b\n c */\n').max, 3);
});
```

- [ ] **Step 5: Write `tools/run-visible.ps1` and run the first visible check**

Run: `pwsh tools/run-visible.ps1 -Name task1 -Command "node --test tools/; cargo build; node tools/comment_budget.mjs"`
Expected: a window opens; `logs/task1.log` ends with `EXIT 0`, contains `comment budget: clean`.

- [ ] **Step 6: Write `CLAUDE.md` and `AGENTS.md`**

`CLAUDE.md` sections: Project overview (Rust rewrite of WoWChat; plan series and spec paths), Module map (filled in as modules land: `config`, `crypto`, `realm`, `game`, `supervisor`), Common commands table (`run-visible.ps1` usage; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `docker build -t wowchat .`), Rules (Global Constraints of this plan, verbatim), Gotchas (Scala source lives on `master`, read it with `git show master:<path>`; attestation file location `/app/attestation`; live tests only with the test account). `AGENTS.md`: one line pointing to `CLAUDE.md`.

- [ ] **Step 7: CI**

`.github/workflows/ci.yml` on push/PR: checkout, `dtolnay/rust-toolchain@1.99` with clippy+rustfmt, `Swatinem/rust-cache@v2`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `actions/setup-node@v4` (24) + `node --test tools/` + `node tools/comment_budget.mjs`, `docker build .`.

- [ ] **Step 8: Commit** (includes the design doc and this plan)

```bash
git add -A && git commit -m "Start the Rust rewrite: clean project, AI rules, comment budget hook, CI"
```

---

### Task 2: Known-answer vectors from the Scala code

**Files:**
- Create: `tools/kat/README.md`, `tools/kat/gen.jsh`, `tools/kat/build-scala-jar.ps1`
- Create (generated, committed): `tests/fixtures/kat/{srp,header_crypt,rc4,hwid,sha1randx,warden,auth_session}.json`

**Interfaces:**
- Produces: fixture JSON files, all byte values as lowercase hex strings. Shapes:
  - `srp.json`: `[{ "account", "password", "a", "B", "g", "N", "s", "A", "M1", "K", "M2_expected" }]`
  - `header_crypt.json`: `{ "wotlk": [{ "session_key", "encrypt_in": [..], "encrypt_out": [..], "decrypt_in": [..], "decrypt_out": [..] }], "basic": [...same...], "tbc": [...] }`
  - `rc4.json`: `[{ "key", "in", "out" }]`; `hwid.json`: `[{ "identity", "uuid", "trailer" }]`
  - `sha1randx.json`: `[{ "seed", "outputs": [16-byte hex ×4] }]`; `warden.json`: per Warden handler method with fixed inputs → output bytes
  - `auth_session.json`: `[{ "account", "build", "realm_id", "server_seed", "client_seed", "session_key", "payload" }]` (CMSG_AUTH_SESSION body for WotLK)

- [ ] **Step 1: Build the Scala jar from master in Docker** — `build-scala-jar.ps1` runs `git worktree add ..\wowchat-scala master`, then `docker build --target builder -t wowchat-scala-kat ..\wowchat-scala` and `docker cp` of `/build/target/wowchat.jar` to `target/kat/wowchat.jar`, then removes the worktree. Run it through `run-visible.ps1 -Name kat-jar`; expected `EXIT 0` and the jar exists.

- [ ] **Step 2: Write `gen.jsh`** — jshell script on the host JDK (`C:\Program Files\Amazon Corretto\jdk25.0.4_10\bin\jshell`) with `--class-path target/kat/wowchat.jar`. Calls Scala objects through `X$.MODULE$` (e.g. `wowchat.realm.HardwareIdTrailer$.MODULE$.forIdentity("TESTBOT")`), sets `SRPClient.a` via `a_$eq`, uses fixed seeds (no randomness). Vectors: SRP ×3 (accounts `TESTBOT`, `A`, a 16-char name), header crypt ×2 keys × 3 consecutive 4-byte headers each direction, RC4 ×2, HWID for identities `TESTBOT`, `testbot`, `  Test-Bot `, SHA1Randx ×1, Warden digest/response functions with fixed inputs, auth session ×2. Where a Scala method is `protected` inside a Netty handler, replicate its few lines of byte writing in the script instead (noted in a comment in `gen.jsh`).

- [ ] **Step 3: Generate and check** — Run: `pwsh tools/run-visible.ps1 -Name kat -Command "jshell --class-path target/kat/wowchat.jar tools/kat/gen.jsh"`. Expected `EXIT 0`, seven JSON files, every array non-empty, `hwid.json` trailers end in `43485731` ("CHW1").

- [ ] **Step 4: Commit** `tools/kat/` and `tests/fixtures/kat/` — "Add known-answer vectors generated from the Scala bot".

---

### Task 3: Configuration

**Files:**
- Create: `src/config/mod.rs`, `src/config/env.rs`, `src/config/defaults.toml`, `tests/config.rs`

**Interfaces:**
- Produces: `pub fn load(file: Option<&Path>, env: &dyn Fn(&str) -> Option<String>) -> Result<Config, ConfigError>`; `pub struct Config { pub discord: DiscordConfig, pub wow: WowConfig, pub guild: GuildConfig, pub channels: Vec<ChannelConfig>, pub filters: Option<FiltersConfig> }` — fields mirror `Config.scala` on master one to one (snake_case), plus `discord.enable_details_reports: bool` (default true), `discord.webhook_relay: bool` (`DISCORD_WEBHOOK_RELAY`, default true), `discord.class_icon_base_url: String` (`CLASS_ICON_BASE_URL`, default `https://raw.githubusercontent.com/svenbledt/wowchat/master/assets/class-icons/`). `pub enum Expansion { Vanilla, Tbc, Wotlk, Cataclysm, Mop }`, `WowConfig { version: String, expansion: Expansion, coa: bool, realm_build: u16, game_build: u16, ... }` with the per-version default builds from `Config.scala` (`getRealmBuild`/`getGameBuild`).
- `defaults.toml` is master's `wowchat.conf` translated to TOML with every `${?VAR}` replaced by the env lookup table in `env.rs` (`const ENV_MAP: &[(&str /*VAR*/, &str /*dotted.key*/)]`).

- [ ] **Step 1: Write the failing tests** in `tests/config.rs`:

```rust
#[test] fn missing_token_is_an_error() { assert!(matches!(load(None, &|_| None), Err(ConfigError::Missing(k)) if k == "discord.token")); }
#[test] fn coa_version_connects_as_335() {
    let c = load(None, &env(&[("DISCORD_TOKEN","t"),("WOW_VERSION","coa"),("WOW_ACCOUNT","a"),("WOW_PASSWORD","p"),("WOW_CHARACTER","c"),("WOW_REALMLIST","h"),("WOW_REALM","r")])).unwrap();
    assert!(c.wow.coa); assert_eq!(c.wow.expansion, Expansion::Wotlk); assert_eq!(c.wow.game_build, 12340);
}
#[test] fn empty_env_value_is_unset() { /* WOW_HARDWARE_ID="" -> c.wow.hardware_id == None */ }
#[test] fn base64_token_wins() { /* DISCORD_TOKEN_BASE64="dA==" and DISCORD_TOKEN="x" -> token "t" */ }
#[test] fn system_channel_disabled_by_default() { /* channels has no System entry unless SYSTEM_MESSAGES_ENABLED=1 */ }
#[test] fn realmlist_host_port() { /* WOW_REALMLIST="logon.x:3725" -> host "logon.x", port 3725; no port -> 3724 */ }
#[test] fn account_upper_cased() { /* WOW_ACCOUNT="bot" -> c.wow.account == b"BOT" */ }
```

Where `env` builds a closure over a slice. Spell the remaining bodies out; values come from `Config.scala`/`wowchat.conf` on master.

- [ ] **Step 2: Run tests (visible) — expect FAIL** (`load` not defined)
- [ ] **Step 3: Implement `load`** — parse `defaults.toml` (embedded with `include_str!`), overlay an optional user TOML file (deep merge), then env per `ENV_MAP` (empty string = unset; `0/1/true/false` for booleans), then validate and build `Config`. Unknown keys in the user file are an error naming the key.
- [ ] **Step 4: Run tests (visible) — expect PASS**
- [ ] **Step 5: Commit** — "Add configuration with the Scala bot's env variables and defaults".

---

### Task 4: Crypto primitives

**Files:**
- Create: `src/crypto/{mod.rs,rc4.rs,srp.rs,header.rs,hwid.rs,sha1_randx.rs}`, `tests/crypto_kat.rs`

**Interfaces:**
- Produces:
  - `pub struct Rc4` — `new(key: &[u8]) -> Self`, `apply(&mut self, data: &mut [u8])` (port `RC4.scala`)
  - `pub struct SrpClient` — `new_with_a(a: BigUint) -> Self`, `new() -> Self` (random 19 bytes, as Scala); `step1(&mut self, account: &[u8], password: &str, b: &[u8], g: &[u8], n: &[u8], salt: &[u8]) -> SrpProof { a_pub: [u8;32], m1: [u8;20] }`; `session_key(&self) -> [u8;40]`; `expected_m2(&self) -> [u8;20]` (port `SRPClient.scala` incl. byte order quirks of `BigNumber.asByteArray`)
  - `pub trait HeaderCrypt: Send { fn init(&mut self, session_key: &[u8]); fn encrypt(&mut self, data: &mut [u8]); fn decrypt(&mut self, data: &mut [u8]); fn is_init(&self) -> bool; }` with `BasicCrypt` (port `GameHeaderCrypt.scala`), `TbcCrypt` (`GameHeaderCryptTBC.scala`), `WotlkCrypt` (`GameHeaderCryptWotLK.scala`: HMAC-SHA1 seeds, RC4 drop 1024)
  - `pub mod hwid { pub fn for_identity(identity: &str) -> Vec<u8>; pub fn configured(cfg: &WowConfig) -> Vec<u8>; pub fn components(trailer: &[u8]) -> Vec<(u8, [u8;32])>; }` (port `HardwareIdTrailer.scala`; `configured` returns empty when not CoA or `hardware_id` is `off`, any case)
  - `pub struct Sha1Randx` — `new(seed: &[u8]) -> Self`, `generate(&mut self, n: usize) -> Vec<u8>` (`warden/SHA1Randx.scala`)

- [ ] **Step 1: Write the failing tests** — `tests/crypto_kat.rs` loads each fixture from Task 2 and asserts equality for every vector, e.g.:

```rust
#[test] fn hwid_matches_scala() { for v in fixture::<Vec<HwidVec>>("hwid") { assert_eq!(hex(&hwid::for_identity(&v.identity)), v.trailer); } }
#[test] fn wotlk_header_crypt_matches_scala() { /* init with session_key, encrypt each encrypt_in in order == encrypt_out; same for decrypt */ }
#[test] fn srp_matches_scala() { /* SrpClient::new_with_a(a).step1(..) -> A, M1; session_key == K */ }
#[test] fn rc4_matches_scala() {} #[test] fn sha1_randx_matches_scala() {}
```

- [ ] **Step 2: Run (visible) — expect FAIL**
- [ ] **Step 3: Implement the five modules** against the Scala sources named above.
- [ ] **Step 4: Run (visible) — expect PASS**
- [ ] **Step 5: Commit** — "Add RC4, SRP6, header crypt, hardware ID trailer and SHA1Randx".

---

### Task 5: Realm login

**Files:**
- Create: `src/realm/{mod.rs,codec.rs,packets.rs,session.rs}`, `tests/realm.rs`

**Interfaces:**
- Consumes: `Config`, `SrpClient`, `hwid::configured`
- Produces: `pub async fn login(cfg: &Config) -> Result<RealmSession, RealmError>`; `pub struct RealmSession { pub host: String, pub port: u16, pub realm_name: String, pub realm_id: u8, pub session_key: [u8; 40] }`; `pub enum RealmError { Refused(AuthResult) /* a retry rarely helps */, Disconnected(String) /* retry soon */, RealmNotFound(String) }`; `pub fn logon_challenge(cfg: &WowConfig, trailer: &[u8]) -> Vec<u8>` (full packet incl. opcode byte).

- [ ] **Step 1: Write the failing tests** in `tests/realm.rs`:

```rust
#[test] fn logon_challenge_layout() {
    // opcode 0x00, then 8 (TBC+) / 3 (Vanilla), size u16 LE = 30 + account + trailer, "WoW\0" as LE int,
    // version bytes 3,3,5, build 12340 LE, "x86", "OSX"/"Win", locale (reversed 4CC as Scala's stringToInt), 0i32, 127,0,0,1, account len, account, trailer
    let p = logon_challenge(&wow("3.3.5","BOT"), &[]);
    assert_eq!(&p[..4], &[0x00, 0x08, 33, 0x00]);
    assert_eq!(&p[p.len()-4..], b"\x03BOT");
}
#[test] fn coa_challenge_appends_trailer() { /* trailer from hwid::for_identity("BOT") is the tail; size field includes it */ }
#[test] fn version_invalid_is_refused() { /* parse challenge response with result 0x09 -> RealmError::Refused */ }
#[tokio::test] async fn realm_list_picks_configured_name_case_insensitive() { /* feed a CMD_REALM_LIST body with two realms, pick "frostmourne" */ }
```

Derive exact expected bytes from `RealmPacketHandler.scala:120-170` on master (`git show master:src/main/scala/wowchat/realm/RealmPacketHandler.scala`), the build CRC table, `RealmPacketDecoder.scala` framing and `RealmPacketHandlerTBC.scala`.

- [ ] **Step 2: Run (visible) — expect FAIL**
- [ ] **Step 3: Implement** codec (port `RealmPacketDecoder/Encoder`), packet builders/parsers, and `login` (connect timeout 10 s, `TCP_KEEPALIVE`, logon challenge → proof with build CRC hash → verify M2 → realm list; Scala's `logonState` guard against a repeated proof). `AuthResult` table and the refused/retry split copied from `RealmPackets.scala` and `RealmPacketHandler.scala`.
- [ ] **Step 4: Run (visible) — expect PASS**
- [ ] **Step 5: Live smoke** — `pwsh tools/run-visible.ps1 -Name realm-live -Command "cargo run -- --realm-only"` with the test account's env in a local `.env` (git-ignored; `main` loads it with `dotenvy` only when `--dotenv` or the file exists). Expected log line `realm ok: <realm name> <host>:<port>`, `EXIT 0`.
- [ ] **Step 6: Commit** — "Add realm login with SRP6 and the CoA hardware ID trailer".

---

### Task 6: Game connection: framing, auth session, CoA attestation

**Files:**
- Create: `src/game/{mod.rs,codec.rs,opcodes.rs,auth.rs,attestation.rs}`, `tests/game_codec.rs`, `tests/attestation.rs`

**Interfaces:**
- Consumes: `RealmSession`, `HeaderCrypt`, `Config`, `hwid::components`
- Produces:
  - `pub struct Packet { pub id: u16, pub body: Bytes }`
  - `pub struct GameCodec { crypt: Box<dyn HeaderCrypt>, pending: Option<(u16, usize)> }` implementing `Decoder<Item = Packet>` / `Encoder<Packet>` (port `GamePacketDecoder.scala` + `GamePacketDecoderWotLK.scala` large-header rule; encoder header 6 bytes encrypted, 4 bytes plain for `CMSG_AUTH_CHALLENGE`, per `GamePacketEncoder.scala`)
  - `pub fn auth_session_wotlk(account: &[u8], build: u16, realm_id: u32, server_seed: u32, client_seed: u32, session_key: &[u8;40]) -> Bytes` (port `GamePacketHandlerWotLK.scala:65-95` incl. `addonInfo`)
  - `pub mod attestation { pub struct Build; pub fn load_configured(path: Option<&Path>) -> Option<Build>; pub fn load(file: &[u8]) -> Result<Build, String>; pub fn respond(build: &Build, challenge: &[u8], session_key: &[u8], hwid: &[(u8,[u8;32])]) -> Option<Vec<u8>>; }` (port `ClientAttestation.scala` whole; newest file in a folder)
  - opcodes: WotLK values from `GamePackets.scala` + `GamePacketsWotLK.scala` as `pub const` in `opcodes::wotlk`, incl. `SMSG_CLIENT_ATTESTATION = 0x06E6`, `CMSG_CLIENT_ATTESTATION = 0x06E7`.

- [ ] **Step 1: Write the failing tests**:

```rust
#[test] fn auth_session_matches_scala() { /* each auth_session.json vector -> identical payload */ }
#[test] fn decodes_header_split_across_reads() { /* encrypt a 6-byte header + 10-byte body with WotlkCrypt; feed the decoder 1 byte at a time -> exactly one Packet with that id and body */ }
#[test] fn decodes_large_header() { /* size 0x8000+: first byte has 0x80, 5-byte header -> correct size and id */ }
#[test] fn encodes_auth_challenge_unencrypted() { /* 4-byte header: size BE incl. 2, id LE */ }
#[test] fn attestation_missing_folder_is_none() { /* load_configured(Some(empty temp dir)) == None, no panic */ }
#[test] #[ignore = "needs WOWCHAT_ATTESTATION_FILE"] fn attestation_matches_scala_on_real_file() { /* compare respond() for 3 fixed challenges to values produced by gen.jsh run with the same file (add to Task 2 when the file is present) */ }
```

- [ ] **Step 2: Run (visible) — expect FAIL**
- [ ] **Step 3: Implement** codec, auth session, attestation.
- [ ] **Step 4: Run (visible) — expect PASS**; run the ignored test once locally with `WOWCHAT_ATTESTATION_FILE` set to the approved client file from `D:\WoW\CDN-3.3.5a\content\loose\` (the user's copy) — expected PASS.
- [ ] **Step 5: Commit** — "Add game framing, WotLK auth session and CoA client attestation".

---

### Task 7: Game session, Warden, supervisor, SIGTERM

**Files:**
- Create: `src/game/{session.rs,chat.rs,warden.rs,events.rs}`, `src/supervisor.rs`, modify `src/main.rs`, `tests/session.rs`, `tests/supervisor.rs`

**Interfaces:**
- Consumes: Tasks 3–6
- Produces:
  - `pub enum GameEvent { Connected { realm: String }, InWorld { character: String }, Chat(ChatMessage), Disconnected { reason: String } }`
  - `pub struct ChatMessage { pub tp: u8, pub lang: i32, pub sender_guid: u64, pub sender: Option<String>, pub channel: Option<String>, pub text: String }`
  - `pub enum GameCommand { SendChat { tp: u8, text: String, target: Option<String> }, Logout }`
  - `pub async fn run_session(cfg: Arc<Config>, realm: RealmSession, events: mpsc::Sender<GameEvent>, commands: mpsc::Receiver<GameCommand>) -> Result<(), SessionError>`; `SessionError::{Refused(String), Disconnected(String)}`
  - `pub struct Backoff { refusals: u32 }` — `fn on_disconnect(&mut self) -> Duration` (always 10 s), `fn on_refused(&mut self) -> Duration` (`min(60 << min(n-1, 5), 1800)` s), `fn on_connected(&mut self)` (reset)
  - `pub async fn supervise(cfg: Arc<Config>, events: mpsc::Sender<GameEvent>, commands: mpsc::Receiver<GameCommand>, shutdown: CancellationToken)`

- [ ] **Step 1: Write the failing tests**:

```rust
#[test] fn backoff_disconnect_is_10s() { assert_eq!(Backoff::default().on_disconnect(), Duration::from_secs(10)); }
#[test] fn backoff_refused_doubles_and_caps() {
    let mut b = Backoff::default();
    let s: Vec<u64> = (0..8).map(|_| b.on_refused().as_secs()).collect();
    assert_eq!(s, vec![60, 120, 240, 480, 960, 1800, 1800, 1800]);
}
#[test] fn parses_guild_chat_wotlk() { /* SMSG_MESSAGECHAT body built per GamePacketHandlerWotLK/GamePacketHandler.parseChatMessage -> ChatMessage { tp: CHAT_MSG_GUILD, text } */ }
#[test] fn skips_addon_messages() { /* lang == -1 -> None */ }
#[test] fn name_query_queue_preserves_order() { /* two chats from unknown guid then SMSG_NAME_QUERY -> both emitted, in order, with the name */ }
#[test] fn warden_responses_match_scala() { /* warden.json vectors */ }
#[tokio::test] async fn sigterm_sends_logout_and_exits_within_5s() { /* in-world mock session; cancel token -> CMSG_LOGOUT_REQUEST written, supervise returns < 5 s */ }
```

- [ ] **Step 2: Run (visible) — expect FAIL**
- [ ] **Step 3: Implement** the session state machine, porting from master's `GamePacketHandler.scala` + `GamePacketHandlerWotLK.scala`: auth challenge → `SMSG_AUTH_RESPONSE` (codes from `GamePackets.AuthResponseCodes`; refused codes → `SessionError::Refused`), char enum → pick `WOW_CHARACTER` (case-insensitive) → player login → `SMSG_LOGIN_VERIFY_WORLD` → `InWorld`, join configured custom channels; ping and keep-alive timers with the Scala intervals (`runPingExecutor`, `GamePacketHandlerTBC.runKeepAliveExecutor`); guild roster refresh timer (request only — parsing lands in plan 3); chat parsing + name query queue; Warden (`WardenHandler.scala`); `SMSG_CLIENT_ATTESTATION` handling (`GamePacketHandlerWotLK.scala:36-60`). `main.rs`: load config, start supervisor, log every `GameEvent` at info (`[guild] Name: text`), handle SIGTERM/Ctrl-C via `tokio::signal`.
- [ ] **Step 4: Run (visible) — expect PASS**
- [ ] **Step 5: Live check** — `pwsh tools/run-visible.ps1 -Name live-1 -Command "cargo run --release"` with the test account; leave running 15 min. Expected in the log: `in world as <character>`, guild chat lines and officer chat lines (the test character is an officer) as people talk, no disconnect; then close the window's process with Ctrl-C → `logged out` within 5 s. Ask the user to watch the window and say a line in guild chat with their main to confirm it appears.
- [ ] **Step 6: Commit** — "Add game session, Warden, chat parsing, reconnect supervisor and clean shutdown".

---

### Task 8: Docker image

**Files:**
- Create: `Dockerfile`, modify `docker-compose.yml` (memory limit 64M / reservation 32M; nothing else), `.dockerignore`

**Interfaces:**
- Produces: image running `/wowchat` as non-root (uid 10001), `/app/attestation` mount unchanged, `ENV` defaults identical to master's `Dockerfile`, `STOPSIGNAL SIGTERM`.

- [ ] **Step 1: Write the Dockerfile** — stage 1 `rust:1.99-alpine` + `musl-dev`, cargo-chef (planner → cook → build `--release --target x86_64-unknown-linux-musl`), `mimalloc` as global allocator in `main.rs`; stage 2 `scratch` with `/etc/ssl/certs/ca-certificates.crt` copied from alpine, `data/` embedded in the binary (no files copied), `WORKDIR /app`, `USER 10001`, `ENTRYPOINT ["/wowchat"]`.
- [ ] **Step 2: Build (visible)** — `pwsh tools/run-visible.ps1 -Name docker -Command "docker build -t wowchat-rs ."`. Expected `EXIT 0`; `docker image inspect wowchat-rs --format '{{.Size}}'` ≤ 20 MB.
- [ ] **Step 3: Run in Docker (visible)** — `docker run --rm --env-file .env -v ${PWD}/attestation:/app/attestation wowchat-rs`, 10 min. Expected: in world, chat lines logged; `docker stats` RSS ≤ 30 MB; `docker stop` → logout logged, container exits in < 5 s.
- [ ] **Step 4: Remove the test image and build cache of this task only** — `docker rmi wowchat-rs`; do **not** run a filtered `docker builder prune` (it removes other projects' cache).
- [ ] **Step 5: Commit** — "Add the static Docker image".

---

## Done when

- `rust-rewrite` branch: `cargo fmt --check`, `clippy -D warnings`, `cargo test`, comment budget sweep, docker build all pass in CI.
- The test character logs into the CoA realm from the Docker image, stays online ≥ 15 min, logs guild chat, survives a forced disconnect (pull network: `docker network disconnect`) by reconnecting after 10 s, and logs out cleanly on stop.
- `CLAUDE.md` module map lists `config`, `crypto`, `realm`, `game`, `supervisor`.
