---
id: T-0578
title: gcc warns `-Winfinite-recursion` on the C of a recursion with no base case
milestone: none
status: done
kind: bug
area: codegen
---

Invariant 7: the generated C is warning-clean. A Dazzle function that recurses with no base
case makes gcc print `-Winfinite-recursion` during `dz run`, against the user's `.dz` line:

```dz
fn depth(n: i32) -> i32 {
    return depth(n - 1) + 1
}
```

Such a function panics with a stack overflow, which is defined (§1.1), so the warning is
noise; the C could silence it, or the checker could warn in Dazzle's own words instead.

## What was done (2026-12-12)

Clang warns too (`all paths through this function will call itself`), and `cl.exe` has the
same warning, C4717. The C keeps the warning off: `-Wno-infinite-recursion` for GCC and clang
(GCC before 12 has no such warning and takes the flag without a word), `/wd4717` in
`MSVC_QUIET`, each beside the others with why. A checker warning in Dazzle's words is not
built: a recursion with no way out is a defined stack overflow (§1.1), and which recursions
have none is a question `dz_flow` does not answer today.

`tests/run/endless_recursion` holds such a function, called behind a condition the C compiler
cannot fold, so every `dz run` of the corpus, which fails on any warning from any compiler,
holds the flags.

| Where | |
|---|---|
| `crates/dz/src/cbuild.rs` | the C flags each compiler gets; `MSVC_QUIET` |
| `tests/run/endless_recursion/` | the program |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
