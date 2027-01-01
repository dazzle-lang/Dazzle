---
id: T-1648
title: A line added above a struct leaves old lines in another module's C
milestone: none
status: done
kind: bug
area: cli
filed: 2027-01-01
---

A field with no default written starts as what its type starts as, and that is made by a function in the code of whatever module builds the
struct, with the field's line. So is a default written for a union's payload. Neither line was counted among those that reach other modules, so a line
added above `pub struct Held { pub pair: Pair<i32> }` at the end of a library's file left the program's C and its debug information with the line before.
A build from nothing had the right one, and nothing else differed. `tools/fuzz_incremental.py --backend cranelift --seed 3033` found it.

They are counted as a written default of a field was. A field of a number, a `bool`, a text, a reference or a pointer starts as zeros, with no
function, and is not: adding a line above a struct of those lowers no other module again.

Held by `line_above_a_library_struct` and `line_above_a_library_union` in `crates/dz/tests/incremental.rs`.

| What | Where |
|---|---|
| which lines reach another module | `crates/dz/src/reuse.rs`: `Interface::item`, `made_at` |
