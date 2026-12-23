---
id: T-0923
title: Only the first C++ header parsed in a build is found in the cache by the next
milestone: M15
status: done
kind: bug
area: tooling
---

Found while measuring [T-0758](T-0758-edit-build-on-windows-6-5.md): the "C and C++ headers" phase
of an edit's build took 280 ms for five or six builds after a new `dz`, then 40 ms. Each of those
builds parsed one more header again, though none had changed.

**Done.** The cache's key held `LIBCLANG_PATH`, which loading libclang sets, so it was right only for
the first header a process parsed. `docs/log/tooling.md` has the rest.

## Where the code is

| What | Where |
|---|---|
| the key | `crates/dz_cppimport/src/disk.rs`, `full_key` |
| the user's `LIBCLANG_PATH`, before `dz` sets it | `crates/dz_cppimport/src/clang.rs`, `by_hand`, `load_from` |
| the test | `crates/dz/tests/headers.rs`, `every_header_a_build_parsed_is_in_the_cache_for_the_next` |
