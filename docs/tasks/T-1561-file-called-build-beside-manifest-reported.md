---
id: T-1561
title: A file called build beside a manifest is reported as a failed fetch
milestone: M12
status: open
kind: bug
area: tooling
filed: 2026-12-29
---

Reported from a real project, 2026-12-29, to be noted and not built before the owner says so. Where a plain file called `build` lies beside the manifest of a project with a library from git, the error is `DZ0007`, "could not fetch …", with
git's "Not a directory" under it: it points at the network and does not name the file. In a project with none it is "cannot create …/build/c: Cannot create a file when that file already exists" on Windows, which at least names the place.

Wanted: one check before the build makes any folder, naming the file in the way.

## Where the code is

| What | Where |
|---|---|
| The fetch's error | `crates/dz_project/src/dependencies.rs`, where it says "could not fetch" |
