---
id: T-1554
title: A constant moved in a library kept its old line in the program that uses it
milestone: M12
status: done
kind: bug
area: backend
filed: 2026-12-29
---

A `pub const`'s value is a function in the C of whatever module uses it, with a `#line` of where the constant is. A line added above the constant in its library left the old one there, in the build in place, so a debugger showed the wrong
line; a build from nothing had it right. What an interface says of where its items are, by which an edit reaches the modules above (T-0650), counted a type's constant and not a module's. It is counted as the other is: only the modules whose
functions reach it are written again.

`tools/fuzz_incremental.py` found it with clang, seeds 2013 and 2015. The seeds from 2000 to 2023, 24 projects and 134 edits, are clean with the fix. It takes `--release` too now:
39 other projects, 242 edits, with clang, gcc, cl and optimised, found nothing.

## Where the code is

| What | Where |
|---|---|
| What counts of an item | `Interface::item`, `crates/dz/src/reuse.rs` |
| The test | `constant_moves`, `crates/dz/tests/incremental.rs` |
