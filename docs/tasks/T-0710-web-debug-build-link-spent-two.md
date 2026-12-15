---
id: T-0710
title: A web debug build's link spent two thirds of an edit's rebuild on DWARF
milestone: M18
status: done
kind: bug
area: build
---

Found timing a 3D game over raylib for a game jam (2026-12-15, the user's question: an
edit's web rebuild was 3 s here, and the user's machine is slower; worth doing at 50%
faster, not at 20%). With a release `dz`, a one-line edit's desktop rebuild was 0.25 s; the
web's was 2.5 to 3.1 s, the link 1.4 to 2.5 s of it. The link alone, by hand, one setting
changed at a time (two cores):

| link of the debug page | time | debug `.wasm` |
|---|---|---|
| as `dz` linked it, `-g` with Asyncify | 2.86 s | 4.44 MB |
| without Asyncify | 1.48 s | 3.34 MB |
| JSPI in place of Asyncify | 1.56 s | 3.34 MB |
| `-gseparate-dwarf` | 1.49 s | 1.89 MB |
| `--profiling-funcs` | 1.10 s | 1.66 MB |
| `-g2`, names only | 0.97 s | 1.66 MB |
| no `-g` at all | 0.96 s | 1.62 MB |
| without the stack-overflow check, or without `preload` | 2.7 to 2.8 s | 4.3 to 4.4 MB |

Asyncify rewrites every function, and the DWARF with it. A web debug build now links with
`-g2`: the page keeps its functions' names, which a panic's stack shows, and drops the DWARF,
which a browser's debugger reads only through an extension; lines are debugged in the
desktop build. The edit's web rebuild is 0.90 to 0.97 s, from 2.5 to 3.1 s.
`a_web_debug_build_keeps_names_and_no_dwarf` pins it, and fails with `-g`.

## Where the code is

| What | Where |
|---|---|
| The debug link's `-g` | `crates/dz/src/cbuild.rs`, where `optimize` is `Debug` in the link |
| The web's own link flags | `crates/dz/src/cbuild.rs`, `web_link_flags` |
| The test | `crates/dz/tests/run.rs`, `a_web_debug_build_keeps_names_and_no_dwarf` |
