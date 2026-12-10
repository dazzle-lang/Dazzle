---
id: T-0540
title: "A number type names its limits: usize::MAX, i32::MIN, f64::EPSILON"
milestone: M12
status: open
kind: feature
area: checker
---

The user's call, 2026-12-10: "we should have usize::MAX and other constants to other types
too". Found writing the shared region's allocator (T-0539), where `usize::MAX` was refused as
an unknown compile-time query (DZ0505), and the code had to be bent around it.

The compiler already knows every limit and uses them where a program cannot name them: an
inclusive range stops at its type's largest value (§10, r204), a float cast to an integer
saturates at the type's `MIN` or `MAX` (§10), and `dz_flow` writes `u32::MAX` in Rust. A
program wanting one writes it out (`0xFFFFFFFF`), or `~0 as usize`, which says nothing of
what is meant. A C++ type's `static constexpr` members already import as associated
constants (`shapes::Buffer::MAX`, §15), so a number type is the case left out.

## What it takes

- **The set.** Integers: `MIN` and `MAX` for `i8` to `i64`, `u8` to `u64`, `isize` and
  `usize` (`usize::MAX` by the target's pointer width, §18's web target included). Floats:
  `MIN`, `MAX`, `EPSILON`, `INFINITY`, `NEG_INFINITY`, `NAN`, and perhaps `MIN_POSITIVE`.
  Which, and their spelling, is the user's to settle before it is built; Rust's names are the
  ones above.
- **Where they come from.** Associated constants of the primitive types (§7.3), resolved as
  `T::NAME` is for a struct's, so a generic `T` bounded by a numeric trait could name
  `T::MAX` too, or a fixed table the checker answers beside `T::size` (§5.5). The first is
  the language's own rule; the second is less to build.
- **Their type and value.** Each has its own type (`usize::MAX: usize`), is a constant
  usable in `const`, `case` and array sizes, and is emitted as C's own (`SIZE_MAX`,
  `INT32_MIN`, written so that no compiler warns: `-INT64_MAX - 1`).
- **Spec and tests.** A §21 row and §5 or §7.3 text; `typed/` and `typeerrors/` cases
  (`u8::MAX + 1` overflows as any constant does), and a run test that prints them.

## Where the code is

| What | Where |
|---|---|
| The error it gives today, an unknown compile-time query | `crates/dz_check/`, DZ0505 |
| `T::size`, `T::align` and the other queries | spec §5.5, `docs/spec/05-types.md` |
| Associated constants | spec §7.3, `docs/spec/07-declarations.md` |
| Where the shared region wanted it | `crates/dz_project/src/std/memory/shared_arena.dz`, `take_kept` |
