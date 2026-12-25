---
id: T-1282
title: A `case` took no type's constant or enum's number, and took a name that nothing has
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-25
---

**A label that is a constant was refused**, `DZ0547` "computed at run time", though §10.3 takes anything known while
compiling: a constant declared in a type (`case Limit::LOW`, `case Self::LOW`, `case Box<u8>::ROOM`), an enum's number
(`case Key::Up as i32`), a constant array's `.len` and an `if` over constants. For the same reason a `static` could not
start as `Limit::LOW` or `Key::Up as i32` (`DZ0553`), nor a type's constant be the latter.

**A label that nothing has was accepted.** `case LIMTI` on an `i32`, a `&str`, a `char` or a `bool`, where there is no
`LIMTI`, was built with an arm that never runs: gcc warned of a statement that is never executed, and clang and MSVC said
nothing. Resolution leaves a bare label to the checker, since it may be a variant, and the checker took a name with no
type for one already reported.

**And its import was called unused.** `import keys::{ UP }` used by `case UP` alone was `DZ0307`, and an opened dependency
`DZ0311`'s neighbour, the unused dependency; to do as they say broke the program.

**Done** (2026-12-25). Two labels of one value are found through the new ones too (`DZ0548`), a name nothing has is
`DZ0301`, and a label that names a constant uses its import.

**Left:** a `case` on an enum names a variant, so a constant of the enum's type, a module's or a type's, is
still `DZ0547` there, as its message says; and `static S: usize = XS.len` is still refused.

## Where the code is

| What | Where |
|---|---|
| Labels | `crates/dz_check/src/check/patterns.rs`, `case_value`, `names_a_value` |
| What is a constant | `crates/dz_check/src/check/paths.rs`, `is_constant` |
| Imports | `crates/dz_resolve/src/walk.rs`, `use_case_constant` |
| Tests | `tests/run/case_of_any_constant`, `tests/errors/case_that_names_nothing.dz`, `crates/dz_driver/tests/opened.rs` |
