---
id: T-1599
title: An element of a list of references cast to a number does not build
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-31
---

`ns[0] as i64` of a `List<&i32>` that is not `mut` was accepted, and then the C compiler refused the C ("pointer expected"), as Cranelift did:

```
let mut made = List<&i32>()
made.push(&n)
let ns = made
println!("{}", ns[0] as i64)
```

`index` of a `List<&i32>` gives a `&&i32`, which C holds as the one pointer (T-0449). The cast read through it twice. `index_mut` gives a `&mut &i32`, two
pointers in C, so a list that is `mut` was right, and T-1527's test had no other.

**Done** (2026-12-31). `referred` goes through every reference that is one pointer in C with the one read, and says the type of what is there. Comparing and
hashing use it too: they were right in C, with the type one reference too many.

Found by `tools/fuzz_convert.py --deep --seed 500000 --count 40000`: 203 cases.

Test: `tests/run/casts_through_references`.

## Where the code is

| What | Where |
|---|---|
| The fix | `referred` in `crates/dz_c/src/lower/coerce.rs` |
| Which reference to a reference is one pointer | `ref_to_ref` in `crates/dz_c/src/types.rs` |
| What reads through one | the `Cast` arm of `crates/dz_c/src/lower/exprs.rs`; `binary` in `crates/dz_c/src/lower/operators.rs` |
