---
id: T-1600
title: An optional mutable reference in an optional of an optional does not build
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-31
---

A `(&mut T)?` given where a `((&T)?)?` is wanted was accepted, and then the C compiler refused the C, as Cranelift did, for any `T`:

```
let a: (&mut i32)? = &mut x
let b: ((&i32)?)? = a
```

Whether an optional is put in another was asked by whether its type has the name of what the outer one holds, and `&mut` has another name than `&`.

**Done** (2026-12-31). It is asked by how many optionals there are, one in the other.

Found by `tools/fuzz_convert.py --deep --seed 500000 --count 40000`: one case.

Test: `in_another` in `tests/run/optional_refs`.

## Where the code is

| What | Where |
|---|---|
| The fix | `optionals`, and the `T` into `T?` arm of `coerce`, in `crates/dz_c/src/lower/coerce.rs` |
