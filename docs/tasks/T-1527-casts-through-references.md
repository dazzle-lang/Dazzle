---
id: T-1527
title: A cast of a reference to a reference reads where it is kept
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** An element of a `List<&i32>` is a reference to a reference, and `as` read through one of the two:

- `ns[0] as i64` printed the address the list keeps, 140702053824632 for a 5. The C compiler refused `as f32`.
- `cs[0] as &str` of a `List<&cstr>`, `ps[0] as usize` of a `List<^i32>`, and `ps[0] as ^u32` were refused (`DZ0511`), and so was calling
  `fs[0]()` of a `List<&mut fn() -> i32>` (`DZ0503`).
- `p as i32` of a `p: ^i32` was accepted without `unsafe`, and gave the address, cut.
- `p as ^Trait` of a pointer to a type that does not implement the trait gave `DZ0801`, "not supported yet", with no line. From a
  pointer to a trait's object to another pointer, and to a `usize`, the C did not build.

**What was done.** A cast reads through every reference there is, as a member's access does (T-1340, T-1341). A pointer converts to a
`usize` and to no other number. A `^Trait` is made of a pointer to a type that implements it, or to the same trait, and `DZ0511`
says so of any other. A pointer to an object casts as the pointer to what it refers to.

Found by `tools/fuzz_convert.py` (T-1531), which asks every pair of types.

## Where the code is

| What | Where |
|---|---|
| Which casts there are, and which make an object | `builtin_cast`, `is_object_of`, `refused_cast`, `crates/dz_check/src/check/operators.rs` |
| A pointer, a view or a function read out of a reference to it | `held_operand`, `read_to`, `crates/dz_check/src/check/access.rs` |
| A function called through references | the end of `call`, `crates/dz_check/src/check/calls.rs` |
| The C of a cast | the `Cast` arm of `crates/dz_c/src/lower/exprs.rs`; `cast`, `crates/dz_c/src/lower/operators.rs` |
| Tests | `tests/run/casts_through_references`, `tests/errors/casts_of_pointers.dz` |
