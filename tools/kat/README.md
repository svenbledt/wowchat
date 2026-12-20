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
