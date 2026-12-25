---
id: T-1236
title: A literal's left-out defaults run before what it writes, or after, by where it stands
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

`struct V { pub a: i32 = n(2); pub b: i32 }`: `V{ b: n(1) }` ran `n(2)` first, on every compiler, and so did a union's payload. With several
values written that run code, all but the last ran first, and that one among the defaults. T-1220 made it so for more literals among a call's arguments, so one literal
did one thing or the other by where it stood and by how many of its values run code.

**Done** (2026-12-25): what is written runs first, in the order it is written, then the defaults left out, in the order the type
declares them, everywhere. A default that writes a static no longer changes what `V{ b: COUNT }` reads.

**The rule was chosen where the spec was silent.** §7.2 said of a call that a default left out runs after every argument given, and
compared its arguments with a literal's fields; for the literal itself it said nothing. It is in §7.2 and §7.3 now.

**The C of a literal changes only where the order can be seen**: a default left out that runs code of the program's, and a value written
that runs code or reads what a default could write. Constants, a type's zero and `std`'s constructors given nothing (`List()`,
`String()`) are no such default; constants, locals and what is made of them no such value. Of the corpus's 356 programs, the bench suite and
three examples among them, three have such a literal, all in `tests/run`; the C of the others is as it was, so nothing was timed.

Tests: `tests/run/literal_defaults_last`, which printed thirteen of its lines in another order, or wrong: `Counted{ read: COUNT }` read 6 for 5.
`tests/run/field_init` had pinned a base's left-out field before the derived literal's written one; its order is the rule's now.

## Where the code is

| What | Where |
|---|---|
| a struct's literal and a union's | `crates/dz_c/src/lower/literals.rs`, `struct_lit`, `union_lit`, `as_written`, `is_still` |
| a default whose moment cannot be seen | `crates/dz_c/src/glue.rs`, `default_is_quiet` |
