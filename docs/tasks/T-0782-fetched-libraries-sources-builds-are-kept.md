---
id: T-0782
title: Fetched libraries, sources and builds, are kept in the project's build folder, not per user
milestone: M15
status: open
kind: feature
area: tooling
---

**Settled (2026-12-22, the user):** a fetched library's sources and what is compiled of it are
kept in the project's `build/`, not in the per-user cache. Deleting a project then frees all it
used, nothing piles up out of sight, and a library's files can be opened and searched in the
project. It revises D-0110, whose checkouts are per user, and the wrappers' place in D-0146.

Today, in `%LOCALAPPDATA%\dazzle` on the user's PC: 769 MB of git checkouts (`git/`), 507 MB of
C++ wrappers (`wrap/`). CMake builds and a recipe's objects are in the project already.

**What it changes:**

- **Checkouts** go to `build/deps/<repository>/<commit>/`, or a name like it. Each project
  downloads its own: a clone is made shallow, at the one commit, if it is not already. Deleting
  `build/` downloads them again, so a build from clean needs the network, which spec §3.2 says.
- **Nothing in them is rewritten**, so they are marked read-only (T-0781) and trusted by their
  path, as `is_pinned_checkout` does for the cache (T-0758).
- **A project's source globs, `dz fmt` and the editor** must not take a library's files in
  `build/` for the project's own.
- **The C++ wrappers move last, after T-0765**: they take minutes to compile, once for each
  library now and once for each project then.
- `std`'s objects, the header answers and the compilers' probes (67 MB) are `dz`'s own, not a
  library's, and stay.
- The old `git/` folder is no longer read; `dz` never deletes it by itself, and says how to.
- Spec §3.2, §15.1, §15.6 and §16.6, a §21 row, D-0110 and D-0146, the tests that name
  `checkout_dir`, and CI's cache of the checkouts.

## Where the code is

| What | Where |
|---|---|
| a checkout's place | `crates/dz_project/src/fetch.rs`, `Fetcher::cache`, `checkout_dir`, `is_pinned_checkout` |
| the per-user folder | `crates/dz_project/src/lib.rs`, `user_cache_dir` |
| the wrappers' place | `crates/dz/src/shared.rs`, `wrap_dir` |
| who asks whether a file is in the cache | `crates/dz/src/query.rs`, `crates/dz/src/fresh.rs`, `crates/dz/src/native.rs` |
