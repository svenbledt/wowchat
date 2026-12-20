# Class icons (2026-12-20)

`assets/class-icons/*.png` come from the 3.3.5a/CoA client at
`D:\WoW\CDN-3.3.5a\content\loose\Data\patch-I.MPQ`, files `Interface\icons\classicon128_<name>.blp`,
converted by `tools/extract-icons`:

```
cargo run --release --manifest-path tools/extract-icons/Cargo.toml -- assets/class-icons <patch-I.MPQ>
```

The tool writes every class icon it finds; only the ones `game::classes::icon_slug` maps are kept.

`<name>` is the class's internal file name from ChrClasses.dbc (the last string column), not its
display name. For seven CoA classes they differ:

| id | Display name | File |
|---|---|---|
| 14 | Felsworn | demonhunter |
| 17 | Knight of Xoroth | fleshwarden |
| 19 | Templar | monk |
| 20 | Bloodmage | sonofarugal |
| 29 | Venomancer | prophet |
| 31 | Primalist | wildwalker |
| 32 | Runemaster | spiritmage |

MoP's Monk (id 10) reuses `monk.png`, which is the CoA client's Templar art.

Class id 10 on CoA ("Hero") has an icon but no name in the Scala table, so it gets no icon.
