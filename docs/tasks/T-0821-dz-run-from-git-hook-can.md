---
id: T-0821
title: `dz` run from a git hook can check a dependency out over the user's own work
milestone: M16
status: done
kind: bug
area: packaging
---

From the audit of 2026-12-22, [AUD-58](../audit-2026-12-22.md#aud-58): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/fetch.rs`, about line 225
- `crates/dz_driver/tests/git_sources.rs`

**Done** (2026-12-22): The `git` that fetches a dependency is run without the variables that name the caller's repository, those `git rev-parse --local-env-vars` lists; the ones that carry settings are kept, as git keeps them for a submodule, since a CI job passes credentials in them. Its hooks folder is now `dz` itself, a file, so it holds none: a relative one was looked for in the checkout. A URL that starts with `-` is not read as an option. `git_sources.rs` fetches with the variables set and holds the other repository to what it was.
