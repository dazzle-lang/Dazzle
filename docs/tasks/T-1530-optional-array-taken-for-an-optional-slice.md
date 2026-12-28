---
id: T-1530
title: An optional array is taken for an optional slice
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** `let q: (&[]i32)? = o`, of an `o: ([2]i32)?`, passed the checker and the C did not build: the array inside was not
made a slice. So were a `(&mut []i32)?`, with nothing asking whether `o` may be written, and the same in an argument, a field, a `push`
and a `return`.

**What was done.** It is `DZ0501`: a slice refers to an array that is somewhere, and one inside another value is not turned into a
reference to itself. `if let &a = o { … }` has the array, whose slice is made there. A `[2]i32` given for a `(&[]i32)?` is a slice of
it as before. An optional of an array is named as it is written, `([2]i32)?`: messages said `[2]i32?`, an array of optionals.

Found by `tools/fuzz_convert.py --deep` (T-1531).

## Where the code is

| What | Where |
|---|---|
| What a value inside another may become | `held_as`, `assignable`, `crates/dz_hir/src/ty.rs` |
| The names of types in messages | `name_of`, `crates/dz_check/src/lib.rs` |
| Tests | `tests/errors/optional_array_as_a_slice.dz` |
