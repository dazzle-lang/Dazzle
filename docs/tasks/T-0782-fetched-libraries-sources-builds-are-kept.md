---
id: T-0782
title: Fetched libraries, sources and builds, are kept in the project's build folder, not per user
milestone: M15
status: done
kind: feature
area: tooling
---

**Settled (2026-12-22, the user):** a fetched library's sources and what is compiled of it are
kept in the project's `build/`, not in the per-user cache. Deleting a project then frees all it
used, nothing piles up out of sight, and a library's files can be opened and searched in the
project. It revises D-0110, whose checkouts are per user, and the wrappers' place in D-0146.

Today, in `%LOCALAPPDATA%\dazzle` on the user's PC: 769 MB of git checkouts (`git/`), 507 MB of
C++ wrappers (`wrap/`). CMake builds and a recipe's objects are in the project already.

**Done (r311)**, as `docs/log/tooling.md` says: checkouts are in `build/deps/`, read-only, and the
project's own globs leave them out. The C++ wrappers are still per user: they move after T-0765,
since they take minutes to compile, once for each library now and once for each project then.
`std`'s objects, the header answers and the compilers' probes (67 MB) are `dz`'s own, not a
library's, and stay.

## Where the code is

| What | Where |
|---|---|
| a checkout's place, and what is known by it | `crates/dz_project/src/fetch.rs`: `deps_dir`, `checkout_name`, `is_pinned_checkout`, `within_checkout` |
| the project's globs | `crates/dz_project/src/lib.rs`, `glob_entries` |
| the per-user folder | `crates/dz_project/src/lib.rs`, `user_cache_dir` |
| the wrappers' place and key | `crates/dz/src/shared.rs`, `wrap_dir`; `crates/dz/src/wrap.rs` |
| who asks whether a file is a checkout's | `crates/dz/src/query.rs`, `crates/dz/src/fresh.rs`, `crates/dz/src/native.rs`, `fix_pass` in `crates/dz/src/main.rs` |
