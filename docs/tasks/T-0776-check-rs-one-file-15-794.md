---
id: T-0776
title: check.rs is one file of 15,794 lines: split by topic
milestone: none
status: done
kind: feature
area: checker
---

The user asked, 2026-12-22, for the compiler's code to be better organised. `check.rs` was
15,794 lines, 13,341 of them one `impl` of 242 methods: too large to read whole, and changed by
78 of the last 300 commits.

## Done (2026-12-22)

It is 676 lines, `Body` and its scopes, and 24 files under `check/`, one to a topic, the
largest `exprs.rs` with 1,232. The code was moved by a script and not changed: compared line by
line with what it was, only `pub(super)` and the module headers were added, and the C and the
diagnostics of the whole corpus are the same.

- A method another file calls is `pub(super)`; one only its own file calls stays private, so
  a file's first look says what the others use of it.
- A child sees `check.rs`'s imports by `use super::*`. A free function another file needs is
  imported in `check.rs`, which is where to look for where it lives.

Left for T-0777: the large functions themselves, `expr_inner` (1,023 lines) and `call` (739).

## Where the code is

| What | Where |
|---|---|
| `Body`, its scopes and what it shares | `crates/dz_check/src/check.rs` |
| Everything else | `crates/dz_check/src/check/`, one file per topic, listed at the top of `check.rs` |
