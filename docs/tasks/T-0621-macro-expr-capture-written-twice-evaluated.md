---
id: T-0621
title: A macro's expr capture written twice is evaluated twice
milestone: none
status: open
kind: design
area: language
---

§12: "`$x` emits a capture exactly as it was written." The spec's own `max!` expands to
`if $a > $b { $a } else { $b }`, so `max!(next_id(), 3)` calls `next_id()` twice. §12.4 says
hygiene makes a macro safe to use without reading its body; this is the one way it is not.
C's macros have the same trap, and so do Rust's `macro_rules!`, where it is avoided by habit.

**To settle (the user's call):** an `expr` capture written more than once is evaluated once,
into a hygienic local, in the order the pattern captured it; or writing one more than once is
an error unless it is a `literal` or an `ident`. Language change: a §21 row.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/12-metaprogramming.md`, §12.2 to §12.4 | the rule and `max!` |
| `crates/dz_macro/src/template.rs`, `write` and `lookup` | where a capture is written into the expansion |
| `crates/dz_macro/src/matcher.rs`, `Binding` and `Captures` | what a capture holds |
