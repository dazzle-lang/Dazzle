---
id: T-1364
title: A dz built from master says it is the release before
milestone: M12
status: done
kind: bug
area: tool
filed: 2026-12-26
---

`dz --version` of a build of `master` said `dz 0.5.0+3f37e78`, 479 commits after 0.5.0. It is read as the release with something added, and a bug report with
it as one about 0.5.0. `dz new` wrote `dazzle = "0.5"` for a language that 0.5 does not have.

Rust's nightly, Zig and Go name the version that is coming, marked as development, with the commit. So does `dz` now: `dz 0.6.0-dev+2511047 (2026-12-26)`,
the day being the commit's. `Cargo.toml` holds `0.6.0-dev` between releases, and the release workflow refuses a tag that is not what it says.
A module's `dazzle = "0.6"` loads in `0.6.0-dev`, as D-0195 has it.

## Where the code is

| What | Where |
|---|---|
| the version | `version` in `Cargo.toml` |
| the commit and its day | `commit` in `crates/dz/build.rs`; printed in `crates/dz/src/main.rs` |
| what a module's `dazzle` line is held to | `Version::this` in `crates/dz_project/src/compat.rs` |
| the tag held to it | "Name the build" in `.github/workflows/release.yml` |
| the test | `the_version_names_the_commit` in `crates/dz/tests/command.rs` |
