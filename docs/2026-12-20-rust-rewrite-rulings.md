# Rust rewrite: decisions taken during Plans 3-5 (2026-12-20)

Every judgment call the implementer made where plan, spec and Scala left a choice, with what it
costs if wrong, and the review findings deferred as minor. Copied from the per-plan ledgers, which
were deleted after the merge.

## Plan 3 (guild features)

### Rulings and fixes

- Ruling: no live tests for plans 3-5 — user 2026-12-20 ("i trust your code tests and reviews") — a live-only bug ships.
- Ruling: text commands dropped, slash commands only — user 2026-12-20 — none.
- Task 1: Ruling: roster members are a BTreeMap<u64, GuildMember> (Scala Map: later guid wins), not Vec — cost: none.
- Task 1: Ruling: guild state and the 60 s request guard live in a pure GuildState (tested); session wiring (query on world join, roster/query arms) has no fake world server — cost: a wiring slip shows only live.
- Task 1: Ruling: the name cache is cleared at 10 000 entries instead of LRU — cost: a burst of name queries once.
- Task 2: Ruling: card builders take a `Player` view (resolved class/race/zone strings, race None for roster entries) instead of GuildMember/WhoEntry directly; offline_member/online_player cover the online-roster ruling — cost: none.
- Task 2: Ruling: online title is `## <Forge> online` as in Scala WhoMessages (plan text said `## Forge online`) — cost: none.
- Task 2: Ruling: achievement card accent 0xF1C40F with a Link button "View achievement" — spec gives no colour — cost: cosmetic.
- Task 3: Ruling: event decisions (blank/own/welcome level) are a pure guild::event_outcome; session wiring untested (no fake world server) — cost: a wiring slip shows only live.
- Task 3: Ruling: a promoted/demoted/removed event with fewer strings than its format needs uses "" (Scala threw IndexOutOfBounds and dropped the event) — cost: a text with an empty name.
- Task 3: Ruling: event colours join/online green, left/removed/offline grey, promoted blue, demoted orange, motd yellow — spec gives no colours — cost: cosmetic.
- Task 3: Ruling: run_session split into Session::new/logout/command/hourly and a Timers struct (clippy too_many_lines) — cost: none.
- Task 3: Ruling: tests/config notification_defaults_match_scala now expects the defaults without backticks (spec item 1) — cost: none.
- Task 4: Ruling: who::answer returns one flat Vec<Card> (each card is posted as its own follow-up, as Scala's separate replies) and takes a Lookup (expansion, coa, icon base) — cost: none.
- Task 4: Ruling: Pending::push returns the request evicted from a full queue so it can still be answered (not-found) — the plan's cap would otherwise leave an interaction hanging — cost: none.
- Task 4: Ruling: WhoEntry keeps class/race/zone ids (cards resolve names); gender byte read and dropped (cards never showed it) — cost: none.
- Task 5: Ruling: CommandReply enum (Ephemeral, Defer, Followup cards, FollowupText, Choices, UpdateCards) executed by discord::commands::reply; bridge stays pure and testable — cost: none.
- Task 5: Ruling: refresh with one card updates the message in place; a list split over several cards is deferred and re-posted as follow-ups (update can only replace one message) — cost: an old multi-card list stays above the new one.
- Task 5: Ruling: commands are registered per server on every GuildCreate (overwrite is idempotent), spawned so the gateway loop never waits on REST — cost: a few REST calls per reconnect.
- Task 5: Ruling: autocomplete answers from the roster (prefix, online first, 25 max), even outside command channels — cost: none.
- Task 5: Ruling: commands that arrive before WoW is in world get "Bot is not online." ephemerally; slash commands before Discord Ready are dropped (no interaction exists then) — cost: none.
- Task 5: Ruling: interaction gateway wiring (InteractionCreate, register) untested beyond to_slash parsing — cost: a wiring slip shows only live.
- Task 6: Ruling: brief's test said note "@sven sven other" keeps `other`; Scala (Discord.scala foundMatch) keeps only the first user a note names, so the test now follows Scala and pins first-hit-only — cost: none, Scala behaviour.
- Task 6: Ruling: role_sync::plan returns RolePlan{add:(id,user,character), remove:(id,user)} instead of bare ids, and AddRole/RemoveRole carry role/user/character names, so the Scala log lines stay verbatim — cost: none.
- Task 6: Ruling: Directory::guilds()/role_members() have default bodies (empty/None) so test directories need not implement them; CacheDirectory implements both — cost: a new Directory impl silently has no role sync.
- Task 6: Ruling: an unparsable GUILD_ROLE_ID or role pattern logs an error once at start and turns role sync off (Scala would throw per roster) — cost: none.
- Task 6: Ruling: tests/bridge snapshot_before_ready_is_applied_later now expects the presence action a roster brings — cost: none.
- Task 7: Ruling: Offer is {flushed: Option<Report>, swallow: bool} instead of the brief's three-variant enum: a new header both flushes the old report and swallows itself, which the enum could not say — cost: none.
- Task 7: Ruling: chunking measures UTF-8 bytes (Scala UTF-16 units), so chunks split a little earlier — cost: an extra card for very long reports.
- Task 7: Ruling: filters see the multi-line plain text and must match it whole (Java matches semantics, as Scala); a pattern without (?s) never filters a report — cost: Scala behaviour kept.
- Final: fixed TextDisplay over 2000 chars rejected by twilight-validate (MAX_TEXT 3500 -> 2000 chars, details counts chars) — discord_validate long_online_list_is_valid / long_details_report_is_valid RED→GREEN, suite green (check.ps1 EXIT 0)
- Final: fixed late/missing SMSG_WHO answering the wrong request — one CMSG_WHO in flight, the next sent on answer/timeout, implausible answers dropped as stale; bridge_who requests_are_sent_one_at_a_time / late_answer_for_expired_request_is_dropped / full_queue_evicts_the_oldest_waiting_request, bridge_commands second_who_waits_for_the_first RED→GREEN, suite green
- Final: fixed interaction replies queued behind slow REST and repeated role changes — Lane::{Main,Interaction,Roles} workers; bridge remembers sent role changes for 10 min; discord_lanes slow_rest_calls_do_not_hold_up_interaction_replies, bridge_role_sync role_change_is_not_repeated_while_discord_catches_up RED→GREEN, suite green
- Final: Ruling: lane workers use unbounded channels — the bridge's 1024 queue still bounds the main lane; interactions are user-paced and role changes are deduplicated — cost: memory if Discord stalls for hours.
- Final: Ruling: empty officer notes strip the role from everyone (Scala does the same) — kept — cost: a rank that cannot read officer notes clears the role.
- Final: Ruling: hourly announcement fires again after every reconnect (Scala [A8]) — kept — cost: an extra announcement per reconnect.

### Deferred minors

- Final: minor (deferred): no fallback text when every follow-up card of a reply fails (reply stays "thinking…").
- Final: minor (deferred): presence re-sent on every roster answer even when unchanged.
- Final: minor (deferred): missing-role warning repeats on every roster answer.
- Final: minor (deferred): guild achievement parse skips Scala's lang -1 / own-guid / GM-field guards (the bot's own achievements would be announced).
- Final: minor (deferred): refresh from a multi-card list leaves the earlier chunks above the new list.
- Final: minor (deferred): GameCommand::Who is sent even when not in world.

## Plan 4 (other expansions)

### Rulings and fixes

- Task 2: Ruling: done before Task 1 (fixtures agent still running); it needs no fixtures — cost: none.
- Task 2: Ruling: instead of a ChatTypes struct, to_wire/from_wire translate between the bridge's TBC numbering and each wire numbering, so routes and the bridge never see Vanilla/MoP numbers — cost: none.
- Task 2: Ruling: tables layered like the Scala trait chain (MoP→Cata→WotLK→TBC→base), so inherited values (e.g. Cata's 0x06E6 attestation, MoP's 0x0705 guild event) match Scala — cost: none.
- Task 5: Ruling: BitWriter::finish flushes a partial bit byte (Scala leaves it in the handler for the next packet; every Scala builder flushes first) — cost: none for Scala-equivalent callers.
- Task 5: Ruling: BitReader::cstring reads to the end when no NUL, like Packet.readString — cost: none.
- Task 1: Ruling: vectors come from the real Scala handlers (one JVM per expansion, EmbeddedChannel, direct calls), not a Java re-implementation like the old auth_session vector — cost: none.
- Task 1: Ruling: Scala quirks captured as-is: MoP chat never reads the sender/receiver name bytes; MoP who writes the name length in characters, not bytes; Cata/MoP chat_system has no vector (Scala throws) — the Rust port reproduces them — cost: none.
- Task 3: Ruling: WotLK functions stay in auth/chat/guild.rs and proto::wotlk calls them, instead of moving them (no churn for the old tests) — cost: none.
- Task 3: Ruling: for_expansion(e) without `coa` — attestation stays a session concern; all expansions map to Wotlk until Tasks 4/6/7 (session still refuses non-WotLK) — cost: none.
- Task 3: Ruling: the codec maps (Op, body) to the expansion's opcode and silently skips ops an expansion lacks (Vanilla keep-alive); chat goes out as a raw Packet with the protocol's per-type opcode; an unsendable chat type is warned and dropped — cost: none.
- Task 3: Ruling: auth_result returns (code, queue position) and AuthInput carries the whole challenge body; Character.guild_guid is u64 (Cata/MoP guild guids are 8 bytes); WardenHandler is Send + Sync (the session is held across awaits) — cost: none.
- Task 4: Ruling: the fixture runner lives in tests/common/proto_kat.rs and is shared by the Cata/MoP tests; chat types in fixtures are Scala's per-expansion numbers, mapped through opcodes::from_wire to the bridge numbering — cost: none.
- Task 4: Ruling: guild_query sends the low 32 bits of the guild guid (Scala `toInt`); the Task 3 WotLK version sent 0 for guids over u32 — fixed in the shared helper — cost: none.
- Task 4: Ruling: TBC has its own addon list (GamePacketHandlerTBC `addonInfo`), so auth_session_base takes the addon bytes — cost: none.
- Task 4: Ruling: Protocol gained keep_alive() (Vanilla false); the session's keep-alive arm is guarded by it; the session now refuses only Cataclysm and MoP — cost: none.
- Task 6: Ruling: truncated_bitpacked_is_none checks "a cut body gives None or the whole body's answer, never another" over every parse vector (Scala stops early in char enum, chat and guild query, so unread tails legitimately still parse), plus strict None for the roster; auth_response (Scala answers AUTH_FAILED for short bodies) and motd (prefix lines) are excluded — cost: a wrong partial parse in an excluded kind goes unnoticed.
- Task 6: Ruling: a compressed packet that inflates to fewer bytes than announced, or announces more than 16 MiB, is a decode error (Scala would zero-fill); with one zlib stream per connection a desync is unrecoverable anyway — cost: a server that pads sizes would disconnect.
- Task 6: Ruling: the codec turns zlib on in with_expansion(Cataclysm); Protocol::wow_connection() has a default None; the encoder sends WOW_CONNECTION plain — cost: none.
- Task 6: Ruling: fixed an off-by-one from plan 1: the queue position skips 10 bytes only when >= 14 bytes follow the code (Scala), not 13 — queue_position_matches_scala RED→GREEN; log line only — cost: none.
- Task 6: Ruling: WotLK parse_chat now passes `op == SmsgGmMessagechat` instead of mapping back to a WotLK id, so Cataclysm reuses it unchanged — cost: none.
- Task 7: Ruling: MoP header crypt is `MopCrypt` (a WotlkCrypt with MoP seeds) instead of a `HeaderCryptKind::Mop` enum, which does not exist in this codebase; Warden MoP is `MopWarden` over the shared Warden with a variant flag — cost: none.
- Task 7: Ruling: header and Warden MoP vectors went into tests/crypto_kat.rs and tests/session.rs, where the other expansions' vectors live (the brief's tests/header_crypt.rs and tests/warden.rs do not exist) — cost: none.
- Task 7: Ruling: rank-update lookups are a pure `mop::rank_change -> Option<Result<event, error line>>`; the protocol logs the Scala line with tracing::error! and drops the event — cost: none.
- Task 7: Ruling: MoP SMSG_GUILD_EVENT uses the non-Cataclysm event ids (the Scala fixtures say so); MoP rank ids above 255 are left out of the u8 rank map; a truncated MoP server MOTD yields no lines (Scala throws) — cost: a realm with rank ids > 255 loses those names.
- Task 7: Ruling: an encrypted MoP client packet over 2^19 - 1 bytes is refused (the 13-bit id leaves 19 bits for the size) — cost: none (chat is far smaller).
- Task 8: Ruling: the refusals were already removed in Tasks 4, 6 and 7, so the expansion test passed at once; RED was shown by putting the MoP refusal back (Refused("Mop is not supported yet")) and reverting — cost: none.
- Task 8: Ruling: the client seed is random, so the test checks the client's auth session against Protocol::auth_session (itself pinned to the Scala fixtures) with the seed read back from the bytes, instead of the fixture body — cost: a bug that only shows with the fixture's own seed is not caught here (the fixture tests catch it).
- Task 8: Ruling: WotLK has no packets fixture, so its scripted server uses hand-built bodies in the layouts the Plan 1 tests pin — cost: none.
- Task 8: Ruling: removed the `opcodes::wotlk` constants and the id-based `parse_chat_wotlk` wrapper (their last users were tests); tests call `parse_chat_tbc(body, gm, ..)` — cost: none.
- Final review: fable reviewer, Ready to merge with fixes; 0 Critical, 2 Important, 10 Minor; all 5 Review Focus items pass.
- Final: fixed scripted session test ignored what the client sends after auth — the server now decrypts each client frame and checks CMSG_CHAR_ENUM, PLAYER_LOGIN, GUILD_QUERY, GUILD_ROSTER and NAME_QUERY before answering; RED shown by sending player_login(guid ^ 1) (Tbc and Mop failed "CmsgPlayerLogin body"), GREEN after revert, suite 254/254 (f788a27).
- Final: Ruling: README "fixtures only" caveat (Important 1) lands in Plan 5 Task 2, before the merge that ships it — no user sees master without it — cost: none.
- Final: Ruling: JOIN_CHANNEL is not driven through the scripted session (needs a channel config file); its builder is pinned by the fixtures and the pairing is one line — cost: a wrong op pairing for custom channels goes unseen until a live run.
- Final: Ruling: declined-to-judge items (Cata/MoP bit orders line by line, the KAT generator, real-server behaviour) stand on the Scala-generated fixtures — the user's rule is tests and reviews, no live runs — cost: a fixture-uncovered field order bug shows only on a real realm.

### Deferred minors

- Final: minor (deferred): the bot's own guild achievement is announced on WotLK and Cata (the achievement check runs before Scala's self/addon checks; MoP already drops it).
- Final: minor (deferred): the encoder drops an op the expansion lacks without a debug! line.
- Final: minor (deferred): inflate does not assert all input was consumed (total_in).
- Final: minor (deferred): 16 MiB zeroed inflate buffer is allocated before validation; cap by data.len() * 1032.
- Final: minor (deferred): Vanilla/TBC/WotLK codec() leaves the expansion to run_session's with_expansion.
- Final: minor (deferred): Op::ALL is a hand-kept copy of the enum; from_id does ~41 chain searches per packet.
- Final: minor (deferred): MoP rank-update error lines print unsigned guid/rank where Scala prints signed (differs only above 2^63 / 2^31).
- Final: minor (deferred): hourly announcement and welcome whisper skip split_for_wow on Cata/MoP (as in Scala); length field wraps over 255/511 bytes.
- Final: minor (deferred): session.rs header comment still says "WotLK".
- Final: minor (deferred): Plan 3 lanes are unbounded channels; who.answer uses Instant::now() where siblings take now.

## Plan 5 (deployment)

### Rulings and fixes

- Task 1: Ruling: the heartbeat is per connection (one Heartbeat in run_session) rather than per process — the first beat of each connection writes, so behaviour is the same — cost: none.
- Task 1: Ruling: /tmp is copied into scratch with --chown=10001:10001 --chmod=1777; a plain COPY gave root:755 (seen in docker export), which would leave the check unhealthy for ever — verified: export shows tmp/ 10001/10001 rwx, `--healthcheck` with no heartbeat exits 1 — cost: none.
- Task 2: Ruling: plain 3.3.5 is listed as "verified through CoA" rather than live-verified — no non-CoA 3.3.5 realm was run — cost: none.
- Task 2: Ruling: the Plan 5 plan file is committed with Task 2's docs (it was untracked) — cost: none.
- Final review: fable reviewer, Ready to merge with fixes; 0 Critical, 4 Important, 9 Minor.
- Final: fixed health heartbeat beat on any frame, EOF included (a bot dropped after login looked healthy) — now beats after a handled packet while in the world, one Heartbeat owned by the supervisor; no_heartbeat_before_the_world RED (old beat restored: "auth challenge and EOF are not a live connection") → GREEN, suite 256/256 (d297bee).
- Final: fixed a user wowchat.toml's [[chat.channels]] was rewritten positionally by GUILD/OFFICER_CHAT_CHANNEL_ID and SYSTEM_MESSAGES_ENABLED (officer chat could land in the public channel) — those env overrides are skipped when the file has its own list, as Scala only applied them where its conf named them; user_channel_list_is_not_rewritten_by_channel_env_vars RED (["public","secret"]) → GREEN, suite 256/256 (d297bee).
- Final: fixed CLAUDE.md module map lacked health (project rule) (d297bee).
- Final: Ruling: Important 4 (attestation folder unreadable by uid 10001) checked read-only on the host: /data/coolify/applications/…/attestation is root 755, CoA64.exe root 644, so readable; CHANGELOG now names the uid — cost: none.
- Final: Ruling: Important 3 (health now depends on the realm being up; Coolify's reaction unverified) stands: the app uses the Compose build pack (docker-compose.yaml in the app folder); unhealthy after ~5 min without the world is the intended signal — cost: a deploy during a realm outage may be shown as unhealthy in Coolify; deploy while the realm is up.
- Final: Ruling: declined-to-judge items (Coolify unhealthy behaviour, 64M with the attestation file, image size, fast restart on a bad token) stand: env-only production config is unchanged and memory was measured in Plan 2 — cost: a Coolify-specific reaction shows only at cut-over.

### Deferred minors

- Final: minor (deferred): README asks for PRESENCE INTENT, which the bot does not request.
- Final: minor (deferred): HOCON conversion note omits ${?VAR} removal, single-quoted regex strings, and guild event `channel`.
- Final: minor (deferred): compose still has the "mount logs directory" hint; the bot logs to stdout only.
- Final: minor (deferred): parity-gap section D keeps the stale "parsed but not honoured" list under the DONE line.
- Final: minor (deferred): --healthcheck runs inside #[tokio::main] and is recognised only as the first argument.
- Final: minor (deferred): tests do not pin the single warning or the healthcheck exit-code mapping.
