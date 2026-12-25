---
id: T-1220
title: A call inside a literal or a value put in an optional runs out of order among a call's arguments
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

**Critical.** Found by the audit of ownership and memory of 2026-12-24 (MO-12). `show(Name{ text:
String(first) }, wipe(&mut names))` ran `wipe` first with clang and gcc, so `first` was read after its
memory was freed; with every compiler, `d(K{ n: say(0) })` with three defaults after it ran the defaults
first. Section 7.2 says each argument is complete before the next, and the ownership checks rely on it.

A literal's fields were made as C text, `.n = say(0)`, and text hides a call from
`Expr::has_call`, which decides what is put in a local before a later argument runs.

**Done** (2026-12-24):

- A designated initialiser is an `Expr` of its own, `Expr::Init`, and the braces of an array another,
  `Expr::Braces`, so what is in them is seen: a struct's, a union's and an optional's fields, a `!->`
  function's result, an array's elements.
- `Expr::raw` checks, in a debug build of the compiler, that its text holds no call. The whole corpus was
  built with it, which found the other places a call was written as text (a debug build's `DZ_LOOP_ALIVE()`,
  the profiler's calls, a `parallel for`'s count, a loop's item no one binds, the tie guards); each is an
  `Expr::Call` now. `Expr::constant` is for the one text that calls and is a constant, the heap's placement.
- A literal that reads what a later argument writes is put in a local too: `show(K{ n: n }, bump(&mut n))`
  gave `K{ n: 6 }` with TCC, clang and gcc, with no call in the literal to see.

`tests/run/literal_arguments_order`: 23 shapes of an argument, each printing the order its calls ran in,
four that copy what the next argument frees, three that read what it writes. It failed before with every C
compiler (seen with TCC, clang, gcc and `cl.exe`). `a_call_within_an_initialiser_is_seen` and
`c_text_is_told_from_a_call` in `dz_c/src/ir.rs`.

`tests/run/arguments_complete` had one line of the bug in what it expected: `[say(1), say(2)][(opt(say(1))
or 0) as usize]` ran the index before the array's last element, against its own rule that what is indexed is
complete first. It prints `1 2 1` now, as the line above it always did.

The C of the corpus was compared before and after: what differs is where a value with a call in it is put in
a local.

## Where the code is

| What | Where |
|---|---|
| the initialisers, `has_call`, the check of `raw` | `crates/dz_c/src/ir.rs` |
| the order of a call's arguments | `crates/dz_c/src/lower/args.rs`, `args_as_listed`, `reads_what_is_written_after` |
| a literal's fields | `crates/dz_c/src/lower/literals.rs`, `coerce.rs`, `returns.rs` |
