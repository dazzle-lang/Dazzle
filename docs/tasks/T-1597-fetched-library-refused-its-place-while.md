---
id: T-1597
title: A fetched library is refused its place while a file in it is open
milestone: none
status: done
kind: bug
area: tooling
filed: 2026-12-31
---

On Windows, `dz build` could stop with "could not fetch … Access is denied. (os error 5)", the library already fetched. A checkout is
made under another name and renamed. A virus scanner may have one of its files open at that moment. The rename was tried again
where Windows said the file was shared (32), but for a file further in a folder it says denied (5). It waits for both now, up to three seconds.

Found by `git_sources` in a run of the whole suite, 2026-12-31.

| What | Where |
|---|---|
| The rename, and its test, which holds a file open | `install_checkout` in `crates/dz_project/src/fetch.rs` |
