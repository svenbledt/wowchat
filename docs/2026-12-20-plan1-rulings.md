# Plan 1 (foundation + CoA login): decisions and deferred items

Collected from the execution ledger on 2026-12-20. Each ruling ends with what it costs if wrong.

## Rulings

- Task 1: Ruling: comment_budget sweep also scans untracked, non-ignored files (git ls-files --others --exclude-standard) — new files are checked before their first commit — cost if wrong: none, strictly wider
- Task 1: Ruling: CI docker job stays red until Task 8 replaces the Scala Dockerfile — branch is not pushed before then — cost: a red CI run if pushed early
- Task 1: Ruling: clippy doc_markdown allowed project-wide — game names (WoW, WotLK, CoA) trip it constantly — cost: unbackticked code names in docs
- Task 2: Ruling: fixture shapes refined — srp stores server values in wire order plus a/A/M1/K/M2; warden.json is one ordered session of steps {plain, encrypted, id, reply}; auth_session carries addon_info parsed from the Scala source (no hand transcription) — consumers in T4/T6/T7 read tools/kat/README.md — cost: none
- Task 2: Ruling: header_crypt applies encrypt/decrypt interleaved per index on one instance — matches how a live connection uses it — cost: none
- Task 3: Ruling: unknown chat type in a channel entry is a config error (Scala silently used -1, which never matched) — fail loudly at start — cost: a config that "worked" by doing nothing now refuses to start
- Task 3: Ruling: user-file key check uses an explicit KNOWN path list (array entries as chat.channels[]) instead of serde deny_unknown_fields — gives the full dotted key in the error — cost: list must grow with new keys
- Task 3: Ruling: clippy missing_errors_doc/missing_panics_doc allowed — "# Errors" sections cannot fit the 2-line comment budget — cost: error cases documented by the error enum instead
- Task 4: Ruling: SrpClient::step1 takes B/g/N/salt in wire order (little endian) — matches the fixture convention and what Task 5 reads off the socket — cost: none
- Task 4: Ruling: integration test files allow clippy::unwrap_used at file level (helpers outside #[test] are not covered by allow-unwrap-in-tests) — cost: none, tests only
- Task 5: Ruling: RealmError gains Unsupported(String) for two-factor accounts (Scala prompted on stdin for a token, impossible in a container) — permanent, like Refused — cost: none for the bot account
- Task 5: Ruling: RealmCodec is stateless (peeks until the whole frame is buffered) instead of Scala's stored id/size — same frames, no state to reset — cost: none
- Task 5: Ruling: a realm-list string without its NUL ends the parse (Scala read past the end) — truncated tail realms dropped — cost: none
- Task 5: Ruling: dotenvy replaced by config::parse_env_file (docker env_file rules: value verbatim to end of line, one quote pair stripped) — the user's .env comes from Coolify and has unquoted spaces dotenvy rejects; dotenvy's error also echoed part of a value — cost: none; real env vars still win over the file
- Task 6: Ruling: attestation cross-check against Scala output on the real file replaced by (a) synthetic-PE unit tests for relocations/IAT masking/refusals/answer layout and (b) the Task 7 live login, where the CoA server itself verifies the answer — avoids writing private-file-derived fixtures and another Scala jar build — cost: a subtle mismatch shows up only live (server disconnect), not in cargo test
- Task 6: Ruling: GameCodec::new(crypt, large_headers) — the 5-byte header only exists for WotLK+, plan 4 passes false for Vanilla/TBC — cost: none
- Task 7: Ruling: run_session takes &mut Receiver<GameCommand> and &CancellationToken (brief had owned receiver) — the supervisor reuses one command channel across reconnects and shutdown must reach the live session — cost: none
- Task 7: Ruling: game auth codes BANNED/SUSPENDED/VERSION_MISMATCH and "character not found" are Refused (slow backoff); Scala treated every game auth failure as a 10 s reconnect and sat idle on a missing character — cost: a transient server error with those codes waits 60 s+
- Task 7: Ruling: Warden module download is counted, not decompressed or written to <name>.bin (scratch image has no writable cwd; the bot never runs it) — replies identical (warden.json passes) — cost: none
- Task 7: Ruling: Backoff resets on InWorld, observed by the supervisor forwarding session events — matches Scala's connected callback — cost: none
- Task 7: Ruling: sigterm test drives run_session against a local fake server and cancels right after Connected (logout before world) — in-world logout verified in the live check — cost: none
- Task 7: Ruling: no SO_KEEPALIVE (tokio has no setter without socket2); the 30 s ping + 60 s read-idle close cover dead links — cost: none
- Task 8: Ruling: empty ENV defaults dropped from the image (empty already means unset in config; Docker flags ENV for secrets) and HEALTHCHECK dropped (scratch has no ps) — cost: none
- Task 8: Ruling: every env value loses one pair of surrounding quotes (docker run --env-file passes WOW_REALM="Pale Reach" literally) — test quoted_env_values_lose_their_quotes — cost: a value that really should start and end with a quote cannot
- Final: Ruling: unknown account on the *challenge* still retries after 10 s (existing test unknown_account_on_challenge_retries_soon kept) — the reviewer only flagged the proof; a typo'd account name gets 360 tries/hour — cost: realm-side rate limit/ban if the account name is wrong

## Deferred minors

- logout packet is sent even before world (harmless no-op encryption, Scala did the same)
- no test feeds a large-header (>0x7FFF) frame split across reads; correct by reading
- an empty real env var hides the .env value locally (not in the image)
- attestation errors log at start and once more (now warn) at the first challenge
