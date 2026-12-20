# Plan 5: Deployment and cut-over Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the Rust bot ready to replace the Scala bot on master: a Docker health check, user docs that describe the Rust bot, and the merge that removes the Scala tree.

**Architecture:** The session touches a heartbeat file while packets arrive; `wowchat --healthcheck` checks the file's age and is the image's `HEALTHCHECK`. README, CHANGELOG and the compose comments are rewritten for the Rust bot. Cut-over is a merge of `rust-rewrite` into `master` (Coolify redeploys master).

**Tech Stack:** Rust 2024, tokio, Docker (scratch image), Coolify.

**Spec:** `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md` (sections Deployment, Config, Rollout). Gap list: `docs/2026-12-20-parity-gap.md` section (D).

## Global Constraints

- Environment variable names and meanings never change (`docker-compose.yml` is the list).
- No GitHub Actions workflow; `pwsh tools/check.ps1` is the gate before every commit.
- The CoA attestation client file is never committed, copied into the image or read in CI.
- Image stays `scratch`, `USER 10001:10001`, `STOPSIGNAL SIGTERM`; compose memory 64M / 32M.
- Comments state only the non-obvious why; at most 2 consecutive comment lines.
- No `unwrap()`/`expect()` outside tests and start-up in `main`.

## Review Focus

1. **The game connection drops and the bot sits in reconnect backoff.** The health check turns unhealthy once no packet arrived for 120 s, and healthy again after the next login. Test: `stale_heartbeat_is_unhealthy` (Task 1).
2. **`/tmp` is missing or not writable** (scratch image, read-only root). The bot keeps running, logs one warning and the health check reports unhealthy instead of crashing. Test: `unwritable_heartbeat_does_not_fail` (Task 1).
3. **A user with a mounted custom `wowchat.conf`.** README explains converting it to `wowchat.toml` and passing its path as the first argument. Checked by reading README (Task 2).
4. **Rollback.** README/CHANGELOG say rollback = redeploy the previous master commit. Checked in Task 2.

---

### Task 1: Health check

**Files:**
- Create: `src/health.rs`
- Modify: `src/lib.rs` (module), `src/main.rs` (`--healthcheck`), `src/game/session.rs` (beat on received packets), `Dockerfile` (writable `/tmp`, `HEALTHCHECK`)
- Test: `tests/health.rs`

**Interfaces:**
- Produces: `health::HEARTBEAT_PATH = "/tmp/wowchat-heartbeat"`, `health::MAX_AGE = 120 s`, `health::Heartbeat::new(path) -> Heartbeat`, `Heartbeat::beat(&mut self, now: Instant)` (writes at most every 10 s, warns once on failure), `health::is_fresh(path, max_age, now: SystemTime) -> bool`.

- [ ] **Step 1: Write the failing tests:** `fresh_heartbeat_is_healthy`, `stale_heartbeat_is_unhealthy` (mtime 121 s old), `missing_heartbeat_is_unhealthy`, `beats_are_throttled` (two beats 5 s apart write once), `unwritable_heartbeat_does_not_fail` (path in a missing directory: `beat` returns, no panic).
- [ ] **Step 2: Run** `cargo test --test health`. Expected: FAIL (no `health` module).
- [ ] **Step 3: Implement.** `main`: `--healthcheck` exits 0 when fresh, else 1, before loading config. Session: one `Heartbeat` per process, beaten on every received packet. Dockerfile: create `/tmp` (mode 1777) in the certs stage and copy it into scratch; `HEALTHCHECK --interval=60s --timeout=5s --start-period=120s --retries=3 CMD ["/wowchat", "--healthcheck"]`.
- [ ] **Step 4: Run** `pwsh tools/check.ps1 -Docker`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** `Report health to Docker from the game heartbeat`.

### Task 2: Docs for the Rust bot

**Files:**
- Modify: `README.md` (rewrite), `docker-compose.yml` (comments only), `docs/2026-12-20-parity-gap.md` (mark section D done)
- Create: `CHANGELOG` (master's history plus a `v2.0.0` entry)

- [ ] **Step 1:** README: what the bridge does; Docker/Coolify setup with env vars (table from `docker-compose.yml`); Discord bot permissions (Manage Webhooks for character relay, Manage Roles for role sync, `applications.commands` scope for slash commands, Message Content intent); slash commands list; `wowchat.toml` instead of HOCON with a conversion note and the first-argument path; building from source (`cargo build --release`, `docker build`); supported versions table (CoA/WotLK 3.3.5 live-verified; Vanilla 1.12, TBC 2.4.3, Cataclysm 4.3.4, MoP 5.4.8 fixtures only); rollback.
- [ ] **Step 2:** CHANGELOG `v2.0.0`: Rust rewrite, webhook relay, Components V2 cards, slash commands, health check, lower memory; note that `wowchat.conf` is replaced by `wowchat.toml`.
- [ ] **Step 3:** compose: replace the `wowchat.conf` mount comment with the `wowchat.toml` one (`command: ["/app/wowchat.toml"]`).
- [ ] **Step 4: Run** `pwsh tools/check.ps1`. Expected: `EXIT 0`.
- [ ] **Step 5: Commit** `Describe the Rust bot in README and CHANGELOG`.

### Task 3: Cut-over

- [ ] **Step 1:** Stop and remove the local `wowchat-live` container; `docker rmi` only the images this work built (`wowchat-rs`, `busybox`).
- [ ] **Step 2:** `git checkout master && git merge --no-ff rust-rewrite` (the branch already deleted the Scala tree, so the merge removes it from master). Run `pwsh tools/check.ps1` on master. Expected: `EXIT 0`.
- [ ] **Step 3:** Push master and `rust-rewrite`. Coolify redeploys master.
