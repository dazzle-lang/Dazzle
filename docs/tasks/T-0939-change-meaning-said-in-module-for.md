---
id: T-0939
title: A change of meaning is said in a module for an older Dazzle
milestone: M12
status: done
kind: feature
area: project
filed: 2026-12-23
---

A change of meaning is worse than a removal: the library builds and does something else. r354, where
`(xs[0], xs[1])` became copies, and r355, where a macro's capture became one value, are two in 0.5.1
(D-0196, point 3).

**0.7's changes, r512 on, have one:** r529, where a cast reads through two references to the number and gave the address of it. It is
`DZ0013`, a warning, in a module for 0.6, at the cast. The changelog's introduction has the rule for the ones to come.

Two more could be told apart only by what a C file or another thread does, so nothing is said of them: r518, the flag of an optional
struct in C code that wrote the struct out by hand, and r522, a queued value dropped with its receiver.

**r354 and r355 get nothing.** They came in 0.5.1, so a line that says 0.5 does not tell which was meant, and 0.6 has read every
such module since without a word.

A warning in a library's module is shown to whoever builds it by `path`, as its others are.

## Where the code is

| What | Where |
|---|---|
| The warning | `address_until_0_7`, `crates/dz_check/src/check/older.rs`, called from the `Cast` arm of `exprs.rs` |
| Whether the module is for an older one | `is_before`, `crates/dz_project/src/compat.rs` |
| The test | `what_means_something_else_is_said_in_an_older_module`, `crates/dz/tests/command.rs` |
