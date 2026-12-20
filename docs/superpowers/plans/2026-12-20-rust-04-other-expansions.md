# Other Expansions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The bot logs in and relays chat on Vanilla 1.12, TBC 2.4.3, Cataclysm 4.3.4 (15595) and MoP 5.4.8 (18414), as well as WotLK/CoA, with the same packets as the Scala bot.

**Architecture:** Incoming opcodes are mapped to one `Op` enum per expansion table. Everything that differs between expansions sits behind one `Protocol` trait, with one implementation per expansion in `game/proto/`. The session calls only the trait and never a WotLK function directly. Cata and MoP get a bit reader/writer, a compressed-packet decoder and their own framing. Every builder and parser is proven against known-answer vectors that the Scala code computes.

**Tech Stack:** Rust 2024, tokio-util codec, `flate2` (pure-Rust `miniz_oxide` backend) for zlib/raw deflate.

**Spec:** `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md`. Byte layouts: `docs/2026-12-20-parity-gap.md` section C, cited as `[C1]`…`[C9]`, and the Scala source (`git show master:src/main/scala/wowchat/game/...`), which wins wherever the two disagree.

## Global Constraints

- Packet layouts, timings and Warden answers match the Scala bot byte for byte. Scala on `master` is the reference.
- Known-answer vectors in `tests/fixtures/kat/` come only from `tools/kat/gen.jsh` run against the Scala jar. Never edit them by hand.
- No `unwrap()`/`expect()` outside tests and `main` start-up. A truncated or malformed packet is `None`/ignored and never panics.
- No live tests: the user accepted fixtures and reviews as the gate (2026-12-20). The README marks these expansions "fixtures only".
- WotLK/CoA behaviour stays exactly as it is: the existing suite is the regression gate on every task.
- `pwsh tools/check.ps1` → `EXIT 0` before every commit.

## Review Focus

1. **A compressed Cata/MoP packet whose deflate stream continues context from the previous packet.** One inflater per connection, kept across packets. Inflating each packet from scratch fails from the second one. Test: `cata_inflater_keeps_context` (Task 6).
2. **A truncated bit-packed packet** (Cata char enum and roster, MoP chat). The parser returns `None` and the session carries on. Test: `truncated_bitpacked_is_none` in Tasks 6 and 7.
3. **A chat type Cata/MoP cannot send** (e.g. a route to `System`). It is logged once per message and dropped; nothing panics (Scala threw). Test: `unsupported_send_type_is_none` (Task 6).
4. **An unknown or unhandled opcode on any expansion.** Ignored, with no table lookup panic. Test: `from_id_unknown_is_none` (Task 2).
5. **A MoP rank update naming a guid that is not in the roster.** The verbatim error line from `[C9]`, and no event. Test: `mop_rank_update_unknown_guid` (Task 7).

---

### Task 1: Known-answer vectors for every expansion

**Files:**
- Modify: `tools/kat/gen.jsh`, `tools/kat/README.md`
- Create: `tests/fixtures/kat/{auth_session_vanilla,auth_session_tbc,auth_session_cata,auth_session_mop,packets_vanilla,packets_tbc,packets_cata,packets_mop,warden_mop}.json`; append `mop` vectors to `header_crypt.json`

**Interfaces:**
- Produces fixture files with this shape (lowercase hex):
  - `packets_<exp>.json` = `{"build": [{"name": "...", "args": {...}, "opcode": n, "body": "hex"}], "parse": [{"name": "...", "opcode": n, "body": "hex", "result": {...}}]}`.
  - Build names: `player_login`, `join_channel`, `chat_<type>`, `name_query`, `who`, `guild_query`, `guild_roster`.
  - Parse names: `char_enum`, `chat`, `name_query`, `who`, `guild_query`, `guild_roster`, `guild_event`, `motd`, `notification`, `invalidate`; MoP adds `guild_motd`, `guild_ranks_update`, `guild_invite_accept`, `guild_member_logged`, `guild_leave`.
  - `result` holds exactly the fields Rust exposes (guid, name, race, class, level, zone, tp, lang, channel, text, achievement, strings, ranks, members…).

- [ ] **Step 1: Extend `gen.jsh`.** Each builder runs on the Scala handler class of that expansion (`GamePacketHandler`, `…TBC`, `…WotLK`, `…Cataclysm15595`, `…MoP18414`), constructed the way `GameConnector` builds it, with reflection for protected methods. Each parse input is written with Netty `ByteBuf` calls that follow the Scala reader line by line. That covers every branch the reader takes: CHANNEL vs non-channel chat, achievement, offline vs online member, empty name. The vector records what the Scala parser returns. Seeds are fixed, as in the existing vectors.
- [ ] **Step 2: Generate** with the commands in `tools/kat/README.md` (Docker-built jar, then jshell). Expected: `wrote tests/fixtures/kat/...` for each file, `git diff --stat` touching only `header_crypt.json` among the old files, and only by appending `mop` vectors.
- [ ] **Step 3: Commit** `Generate known answers for Vanilla, TBC, Cataclysm and MoP from the Scala bot`.

### Task 2: Opcode and chat-type tables

**Files:**
- Modify: `src/game/opcodes.rs`, `src/game/chat.rs` (`tp`)
- Test: `tests/game_opcodes.rs`

**Interfaces:**
- Produces:
  - `pub enum Op` with one variant per opcode the bot sends or handles (the union of `[C3]`). Names are CamelCase of the Scala constant, e.g. `SmsgAuthChallenge`, `CmsgKeepAlive`, `WowConnection`, `SmsgCompressedData`, `SmsgGuildRanksUpdate`.
  - `pub fn id(e: Expansion, op: Op) -> Option<u16>` and `pub fn from_id(e: Expansion, id: u16) -> Option<Op>`.
  - `pub fn chat_opcode(e: Expansion, tp: u8) -> Option<u16>`: `CMSG_MESSAGECHAT` up to WotLK; the per-type opcode for Cata and MoP; `None` for a type the expansion cannot send.
  - `pub struct ChatTypes { say, guild, officer, yell, whisper, emote, text_emote, channel, system, achievement, guild_achievement: u8 }` and `pub fn chat_types(e: Expansion) -> &'static ChatTypes`, with the values in `[C4]`. `tp::*` stays as the TBC+ table, so the bridge is unchanged.

- [ ] **Step 1: Write the failing tests.** `opcode_tables_match_scala` asserts every value listed in `[C3]` for each expansion, plus WotLK's current constants. `from_id_unknown_is_none` (Review Focus 4) checks `0xFFFF` on every expansion. `chat_types_vanilla` checks SAY 0x00, GUILD 0x03, WHISPER 0x06, CHANNEL 0x0E, SYSTEM 0x0A. `chat_opcode_mop_guild` gives `0x0CAE`, and `chat_opcode_cata_system_is_none`.
- [ ] **Step 2: Run** `cargo test --test game_opcodes`. Expected: FAIL (unresolved `Op`).
- [ ] **Step 3: Implement** one `static` table per expansion (a `&[(Op, u16)]` slice). `from_id` searches it linearly: there are about 40 entries, so this is cheaper than building a map. Keep `opcodes::wotlk` constants only until Task 3 removes their last user.
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Add the opcode and chat-type tables of every expansion`.

### Task 3: Protocol trait, WotLK behind it

**Files:**
- Create: `src/game/proto/{mod.rs,wotlk.rs}`
- Modify: `src/game/session.rs`, `src/game/{auth,chat,guild}.rs` (WotLK functions move to `proto/wotlk.rs`), `src/game/mod.rs`
- Test: the existing suite (pure refactor) plus `tests/game_proto_wotlk.rs`

**Interfaces:**
- Produces `pub trait Protocol: Send + Sync` in `proto/mod.rs`, with `pub fn for_expansion(e: Expansion, coa: bool) -> Box<dyn Protocol>`. Methods (bodies are `Bytes`; `None` = malformed or not for us):
  - `auth_session(&self, a: &AuthInput) -> Bytes`. `AuthInput { account, build, realm_id, server_seed_body: &[u8], client_seed, session_key: &[u8; 40] }` (each expansion reads its seed out of the challenge body).
  - `auth_ok(&self, body) -> Result<(), u8>`
  - `char_enum(&self, body, name) -> Option<Character>`, where `Character { guid, race, class, guild_guid }`
  - `player_login(&self, guid) -> Bytes`
  - `join_channel(&self, id, name) -> Bytes`
  - `parse_chat(&self, op: Op, body, self_guid, wants) -> Option<ParsedChat>`, where `ParsedChat::{Message(ChatMessage), Achievement { guid, id }}`
  - `build_chat(&self, tp, lang, text, target) -> Option<(u16, Bytes)>`
  - `name_query(&self, guid) -> Bytes`, `parse_name(&self, body) -> Option<(u64, String, u8)>`, `parse_invalidate(&self, body) -> Option<u64>`
  - `who(&self, name) -> Bytes`, `parse_who(&self, body) -> Option<Vec<WhoEntry>>`
  - `guild_query(&self, guild_guid: u64, self_guid: u64) -> Bytes`, `parse_guild_query(&self, body) -> Option<(String, BTreeMap<u8, String>)>`
  - `guild_roster(&self) -> Bytes`, `parse_roster(&self, body) -> Option<Roster>`, where `Roster { motd, members }`
  - `parse_guild_event(&self, op: Op, body, roster: &GuildSnapshot) -> Option<(GuildEventKind, Vec<String>)>`
  - `parse_motd(&self, body) -> Option<Vec<String>>`, `parse_notification(&self, body) -> Option<String>`
  - `keep_alive(&self) -> bool`, `time_sync(&self) -> bool`
  - `codec(&self) -> GameCodec`, `warden(&self, session_key) -> Box<dyn WardenHandler>`
- `WardenHandler` is the trait the current `warden::Warden` gets: `fn handle(&mut self, encrypted: &[u8]) -> (u8, Option<Vec<u8>>)`.
- The session keeps a `Box<dyn Protocol>` and dispatches on `opcodes::from_id(expansion, id)`.

- [ ] **Step 1: Write `tests/game_proto_wotlk.rs`.** It runs the existing WotLK vectors (`auth_session.json`, the chat, roster and who tests) through `for_expansion(Wotlk, false)`. Expected: FAIL (no `proto`).
- [ ] **Step 2: Move** the WotLK code behind the trait, without changing any behaviour. Free functions stay `pub` in `proto::wotlk`, so the old tests keep their imports after a path update.
- [ ] **Step 3: Run** `cargo test`. Expected: every test that passed before still passes.
- [ ] **Step 4: Commit** `Put the WotLK packets behind a protocol trait`.

### Task 4: Vanilla and TBC

**Files:**
- Create: `src/game/proto/{vanilla.rs,tbc.rs}`
- Modify: `src/game/proto/mod.rs`, `src/game/session.rs` (accept Vanilla and TBC)
- Test: `tests/game_proto_vanilla_tbc.rs`

**Interfaces:**
- Consumes: Task 1 fixtures, Task 2 tables, Task 3 trait.
- Produces: `proto::vanilla::Vanilla` and `proto::tbc::Tbc` implementing `Protocol` per `[C5]`/`[C6]`. Codec: 4-byte server headers, no large header. Header crypt: `Basic` (Vanilla) and `Tbc`, which already exist.

- [ ] **Step 1: Write the failing tests.** `auth_session_vanilla` and `auth_session_tbc` compare against the fixtures byte for byte. `packets_vanilla` and `packets_tbc` run every build and parse vector. `vanilla_who_has_no_gender` comes from a fixture parse. `vanilla_roster_layout` comes from a fixture.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** TBC calls Vanilla wherever Scala TBC does not override, so there is no copy. Vanilla has no keep-alive, time sync, MOTD or GM chat (`keep_alive() == false`). Neither has CoA attestation.
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Speak the Vanilla and TBC world protocols`.

### Task 5: Bit reader and writer

**Files:**
- Create: `src/game/bits.rs`
- Test: `tests/game_bits.rs`

**Interfaces:**
- Produces:
  - `BitWriter`: `bit(bool)`, `bits(value: u32, count: u8)`, `flush()`, `bit_seq(guid: u64, order: &[u8])` (writes a bit for each byte of `guid` that is non-zero), `xor_byte_seq(guid, order)` (writes `b ^ 1` only for non-zero bytes), `bytes(&[u8])`, `finish() -> Bytes`. MSB-first, as `GamePacketHandlerCataclysm15595.scala` 291-338.
  - `BitReader` over `&[u8]`: `bit() -> Option<bool>`, `bits(count) -> Option<u32>`, `reset()` (byte-aligns), `bit_seq`, `xor_byte_seq` (fills a `[u8; 8]` guid), plus byte reads shared with `Reader`. Mirrors `common/Packet.scala`.

- [ ] **Step 1: Write the failing tests.** `bits_round_trip`, `writer_msb_first` (`bits(0b101, 3)` then `flush` → `0xA0`), `xor_skips_zero_bytes`, and `reader_past_end_is_none`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --test game_bits`. Expected: pass.
- [ ] **Step 5: Commit** `Add the bit reader and writer of the Cataclysm and MoP packets`.

### Task 6: Cataclysm 4.3.4

**Files:**
- Create: `src/game/proto/cata.rs`
- Modify: `src/game/codec.rs` (compressed packets), `Cargo.toml` (`flate2 = { version = "1", default-features = false, features = ["rust_backend"] }`), `src/game/session.rs` (`WOW_CONNECTION`)
- Test: `tests/game_proto_cata.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 3 and 5.
- Produces:
  - `proto::cata::Cata` per `[C8]`.
  - `GameCodec` decodes `id & 0x8000` as a `u32 LE` size plus zlib, with one `flate2::Decompress` per codec kept across packets. The encoder sends `WOW_CONNECTION` and `CMSG_AUTH_CHALLENGE` (0x0449) plain.
  - On `WowConnection`, the session replies with the plain string from `[C8]`.

- [ ] **Step 1: Write the failing tests.**
  - `auth_session_cata` and `packets_cata` (all vectors).
  - `cata_inflater_keeps_context` (Review Focus 1): two packets deflated with one shared stream decode in order.
  - `truncated_bitpacked_is_none` (Review Focus 2): every parse vector cut at each length gives `None`, never a panic.
  - `unsupported_send_type_is_none` (Review Focus 3).
  - `wow_connection_reply_is_plain`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Speak the Cataclysm 4.3.4 world protocol`.

### Task 7: MoP 5.4.8

**Files:**
- Create: `src/game/proto/mop.rs`
- Modify: `src/game/codec.rs` (MoP framing), `src/crypto/header.rs` (MoP seeds), `src/game/warden.rs` (MoP variant), `src/game/session.rs` (MoP guild-event packets)
- Test: `tests/game_proto_mop.rs`, plus MoP vectors in `tests/header_crypt.rs` and `tests/warden.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 3, 5 and 6.
- Produces:
  - `proto::mop::Mop` per `[C9]`.
  - `HeaderCryptKind::Mop` with the seeds from `[C1]`.
  - MoP `GameCodec` framing and the `SMSG_COMPRESSED_DATA` raw-deflate path from `[C2]`.
  - `warden::MopWarden` implementing `WardenHandler`: 32-byte module name, `u32` length prefix, SHA1+SHA-256 digest.
  - `parse_guild_event` handles the five MoP guild packets, with roster lookups and the verbatim error lines.

- [ ] **Step 1: Write the failing tests.**
  - `auth_session_mop`, `packets_mop`, `header_crypt_mop` and `warden_mop` (fixtures).
  - `mop_rank_update_unknown_guid` (Review Focus 5): no event, plus the exact error text.
  - `truncated_bitpacked_is_none` for MoP.
  - `mop_frame_round_trip`: encrypted 4-byte header, `size << 13 | id`.
- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test`. Expected: pass.
- [ ] **Step 5: Commit** `Speak the MoP 5.4.8 world protocol`.

### Task 8: Every expansion through the session

**Files:**
- Modify: `src/game/session.rs` (remove the WotLK-only refusal; per-protocol keep-alive and time sync; CoA attestation only for WotLK with `coa`), `src/main.rs` if needed, `CLAUDE.md` module table
- Test: `tests/game_session_expansions.rs`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Write the failing test.** `session_logs_in_on_every_expansion` drives `run_session` against a scripted in-process TCP server per expansion. The server sends the fixture auth challenge, auth OK, char enum, verify world and one guild chat line, all framed and encrypted by the codec. The test expects `GameEvent::InWorld` and the `Chat` event, and asserts that the client's auth session bytes equal the fixture.
- [ ] **Step 2: Run.** Expected: FAIL (`… is not supported yet` for non-WotLK).
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** `Log in on every supported expansion`.
