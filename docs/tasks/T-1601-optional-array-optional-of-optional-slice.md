---
id: T-1601
title: An optional array is taken for an optional of an optional slice
milestone: none
status: done
kind: bug
area: checker
filed: 2026-12-31
---

`([2]T)?` given where a `((&[]T)?)?` is wanted passed the checker, and the array inside was not made a slice. clang refused the C. TCC took it, and the slice's
address and length were the array's bytes: safe code read what was at no address.

```
let xs: ([2]i32)? = [5, 6]
let b: ((&[]i32)?)? = xs    // with TCC, a slice with a length of 0; of `&i32`s, a crash
```

It is what T-1530 refuses of an `(&[]T)?`, which looked at one optional alone. A `[2](&[]T)?` of a `[2][2]T` was the same.

**Done** (2026-12-31). It is `DZ0501` however many optionals the slice is in. An array given itself, `[5, 6]`, is a slice of it as before. No program that this
refuses was right with any compiler.

Found by `tools/fuzz_convert.py --deep --seed 600001 --count 50000`: 7 cases.

Test: `tests/errors/optional_array_as_a_slice.dz`.

## Where the code is

| What | Where |
|---|---|
| What a value inside another may become | `held_as` in `crates/dz_hir/src/ty.rs` |
