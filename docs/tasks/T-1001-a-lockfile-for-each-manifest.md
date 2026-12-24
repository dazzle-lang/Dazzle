---
id: T-1001
title: Manifests of one folder overwrite each other's lockfile
milestone: none
status: done
kind: bug
area: project
filed: 2026-12-24
---

GAME-21 of `docs/audit-game-2026-12-24.md`. The lockfile was `dazzle.lock` beside the root manifest, whatever
the manifest's name, so two programs of one folder shared it, and each build dropped what only the other
fetches. The next build resolved a `version` again, and could get another commit.

## Where the code is

| What | Where |
|---|---|
| which file | `crates/dz_project/src/fetch.rs`, `lockfile_of` |
| reading and writing it | `crates/dz_project/src/fetch.rs`, `Fetcher::new` and `save` |
| what is said once it is written | `crates/dz/src/main.rs`, `analyse_selecting_for_build` |

**Done** (2026-12-24): each manifest has a lockfile named after it, and one with none yet starts from the folder's
`dazzle.lock` (D-0211, open). Test: `each_manifest_of_a_folder_has_its_own_lockfile` in
`crates/dz_driver/tests/git_sources.rs`, with a tag that has moved in between.

**Not covered**: nothing deletes a `dazzle.lock` that no manifest uses any more.
