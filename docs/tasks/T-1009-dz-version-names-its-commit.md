---
id: T-1009
title: dz --version names the commit of a build that is not a release
milestone: none
status: done
kind: feature
area: cli
filed: 2026-12-24
---

GAME-10 of `docs/audit-game-2026-12-24.md`. Every build after 0.5.0 said `dz 0.5.0`.

## Where the code is

| What | Where |
|---|---|
| asking git | `crates/dz/build.rs`, `commit` |
| the text | `crates/dz/src/main.rs`, `--version` |

**Done** (2026-12-24): `dz 0.5.0+04a41ce`, always seven digits, since git's own short form is as long as the
clone it is asked in needs. A release says its tag, as before. Without git, or in sources that are not a
checkout, it says the version alone. Test: `the_version_names_the_commit` in `crates/dz/tests/command.rs`.

**Not covered**: a build with changes that are not committed names the commit they are on, and does not say so:
finding out would run git at every build. The first build after a commit compiles the `dz` crate again.
