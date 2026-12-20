# CLAUDE.md

## Project overview

WoWChat is a Discord ↔ World of Warcraft chat bridge: a bot character logs into a WoW realm and
relays guild/officer/custom-channel chat both ways, posts guild events, and answers who/online
commands. This branch (`rust-rewrite`) is a full Rust rewrite of the Scala bot on `master`.

- Design: `docs/superpowers/specs/2026-12-20-rust-rewrite-design.md`
- Plans: `docs/superpowers/plans/2026-12-20-rust-0N-*.md` (1 foundation + CoA login, 2 Discord relay,
  3 guild features, 4 other expansions, 5 deployment)
- Production runs Conquest of Azeroth (CoA: a 3.3.5a client with extras) in Docker on Coolify,
  configured only by environment variables.

## Module map

| Module | Responsibility |
|---|---|
| `config` | env vars + optional TOML file → `Config` (same variable names as the Scala bot) |
| `crypto` | RC4, SRP6, header crypt per expansion (Basic, TBC, WotLK, MoP), CoA hardware ID trailer, SHA1Randx |
| `realm` | realm (logon) server: SRP6 login, realm list → `RealmSession` |
| `game` | world server: framing codec (zlib for Cata/MoP), opcode tables, one `proto::Protocol` per expansion (Vanilla, TBC, WotLK, Cata, MoP: auth, login, chat, guild, who), session, Warden, CoA attestation |
| `supervisor` | reconnect timing, SIGTERM logout |
| `health` | heartbeat file beaten while in the world; `wowchat --healthcheck` for Docker |
| `bridge` | routes, formatting, links, emoji, tags and filters between WoW chat and Discord; guild events, /who answers, role sync plan, Details! reports |
| `discord` | twilight gateway + REST, cache directory, channel webhooks, bot messages, Components V2 cards, slash commands, role changes |

Update this table when a module lands or changes responsibility.

## Common commands

Run builds and tests directly in the shell; redirect long output to a file and read its tail.

| Task | Command |
|---|---|
| Optional: watchable window + log | `pwsh tools/run-visible.ps1 -Name <log> -Command "<cmd>" -Wait` (log in `logs/<log>.log`, last line `EXIT <code>`) |
| Format check | `cargo fmt --check` |
| Lint | `cargo clippy --all-targets -- -D warnings` |
| Test | `cargo test` |
| Comment budget | `node --test tools/comment_budget.test.mjs && node tools/comment_budget.mjs` |
| Docker image | `docker build -t wowchat-rs .` |
| **All checks before a push** | `pwsh tools/check.ps1` (add `-Docker` for the image build; runs in the shell, log in `logs/check.log`) |

There is **no hosted CI** (GitHub Actions minutes are reserved for other projects): never add a
workflow under `.github/`; `tools/check.ps1` is the gate.

## Rules

- Packet layouts, timings (ping, keep-alive, roster refresh) and Warden answers match the Scala bot
  byte for byte. The Scala source is the reference: `git show master:src/main/scala/wowchat/<path>`.
- Environment variable names and meanings never change (`docker-compose.yml` is the list).
- No `unwrap()`/`expect()` outside tests and start-up in `main`; errors via `thiserror` in modules,
  `anyhow` at the top.
- Comments state only the non-obvious why. A hook blocks more than 2 consecutive comment lines
  (file header at line 1 exempt); longer reasoning goes in a dated `docs/` page with a pointer.
- Tests first: write the failing test, watch it fail, then implement.
- Known-answer vectors in `tests/fixtures/kat/` come from the Scala code (`tools/kat/`); never
  edit them by hand.

## Gotchas

- The CoA attestation client file (`/app/attestation` in the container, `attestation/` locally)
  is private: never commit it, copy it into the image, or read it in CI.
- Live tests run with the **production** values from the local `.env` (git-ignored) while the
  production bot is stopped (user's rule, 2026-12-20). Never test `@everyone` live.
- Two clients on one account kick each other off: never run a local bot with the production
  account while production is up.
- `docker builder prune --filter until=…` deletes cache **older** than the filter, i.e. other
  projects' cache. Remove only the images you built.
