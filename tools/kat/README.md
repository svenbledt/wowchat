# Known-answer vectors

`tests/fixtures/kat/*.json` hold byte-exact answers computed by the Scala bot on `master`. The
Rust tests must reproduce them, which proves the port matches the bot that works in production.

Regenerate (only needed when a new vector is added):

```powershell
pwsh tools/run-visible.ps1 -Name kat-jar -Command "pwsh tools/kat/build-scala-jar.ps1" -Wait
pwsh tools/run-visible.ps1 -Name kat -Command "jshell --class-path target/kat/wowchat.jar tools/kat/gen.jsh" -Wait
Remove-Item target/kat -Recurse -Force   # the jar is only needed while generating
```

`build-scala-jar.ps1` builds master in a temporary worktree inside Docker and removes both the
worktree and the image afterwards. All values are lowercase hex. Conventions:

- `srp.json`: `B`, `g`, `N`, `s` are in wire order (little endian, as the realm server sends
  them); `a` is big endian; `A`, `M1`, `K`, `M2_expected` are the bytes as written to / compared
  against the wire.
- `header_crypt.json`: one crypt instance per vector; the three `encrypt_in` (6-byte client
  headers) and `decrypt_in` (4-byte server headers) are applied in order, interleaved
  encrypt/decrypt per index.
- `warden.json`: `steps` are fed in order to one handler; `encrypted` is what the server sends,
  `reply` what the client answers (`null` when it sends nothing).
- `auth_session.json`: `payload` is the CMSG_AUTH_SESSION body; `addon_info` is read from the
  Scala source.
- `header_crypt.json` `mop`: `GameHeaderCryptMoP`, same shape and keys as `wotlk`.
- `warden_mop.json`: like `warden.json` with `WardenHandlerMoP18414`; `encrypted` is the whole
  server body (`u32 LE length` + RC4 bytes), and every `reply` starts with its `u32 LE` length.

`gen.jsh` runs `gen_expansion.jsh` once per expansion in its own jshell (`-R-Dkat.exp=vanilla|tbc|
cata|mop`; log in `target/kat/gen-<exp>.log`), because the Scala bot fixes its expansion once per
JVM. That script loads a HOCON config through `WowChatConfig`, sets `Global.config`, and drives
the real handler (a subclass that only records `handleGuildEvent`/`handleAchievementEvent`) in a
Netty `EmbeddedChannel`:

- `auth_session_<exp>.json`: the handler's answer to `challenge` (the whole SMSG_AUTH_CHALLENGE
  body). `scala.util.Random` is seeded with `random_seed`, so `client_seed` =
  `new java.util.Random(random_seed).nextInt()`. `opcode`/`body` are the packet it sent.
- `packets_<exp>.json`: `build` entries are what the handler sent or wrote for `args`
  (`opcode`/`body` null plus `error` when Scala throws, e.g. `chat_system` on Cata/MoP). `parse`
  entries: `body` was written field by field after the Scala reader, `case` names the branch,
  `input` holds generator values the result does not show, and `result` is what Scala returned
  (`null` for `None` or no event). Guids are unsigned decimals; Scala `Byte`s are printed unsigned.
  Guild events (`guild_event` and the MoP packets) record what reached `handleGuildEvent`;
  `guild_ranks_update` runs against the roster and ranks parsed just before (`input.snapshot`).
