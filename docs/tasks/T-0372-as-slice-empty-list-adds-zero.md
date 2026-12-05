---
id: T-0372
title: as_slice of an empty List adds zero to a null pointer, which UBSan reports
milestone: M12
status: done
kind: bug
area: codegen
---

**Done (2026-12-05).** `slice_range` takes a start of `0` (or none) as the pointer itself,
and any other as `(s ? p + s : p)`, a pointer read twice put in a temporary first.
`tests/run/empty_slices` slices an empty list, at zero and at a start computed at run time,
an empty slice's sub-slice and an empty string's bytes, and is clean under clang 19's UBSan,
where master's compiler drew "applying zero offset to null pointer" at `list.dz:46`.

**What is wrong (found 2026-12-05, by T-0370's agent).** An empty `List` has no array, so
its `m_data` is null, and `as_slice` is `m_data[0..m_len]`, which `slice_range` lowers as
`(T*)(m_data + 0)`. Adding anything to a null pointer is undefined in C, zero included
(C11 6.5.6; C++ allows it, C does not). clang 19's UBSan reports it, "applying zero offset to
null pointer" at `list.dz:46`, in `tests/run/bit_set` and as the ties fuzzer's only "hole" on
this machine. CI's sanitizer job passes only because its clang is older. Any slice of an
empty slice whose pointer is null, `xs[i..j]` with `i` zero at run time, is the same.

**The fix.** In `slice_range` (`crates/dz_c/src/lower.rs`): a start that is the literal `0`
(or missing) takes `data` as it is, with no addition; any other start is
`(s ? data + s : data)`, which an optimising C compiler folds back to `data + s` (the two are
equal wherever both are defined), so it costs nothing at `-O1` and up. Not a sentinel array
for empty lists: a null pointer comes from C too, and from every empty slice Dazzle makes.

## Where the code is

| What | Where |
|---|---|
| A slice's pointer | `slice_range` in `crates/dz_c/src/lower.rs` |
| The list's slice | `as_slice`, `as_mut_slice` in `crates/dz_project/src/std/collections/list.dz` |
| What reported it | `tests/run/bit_set` under `every_program_is_clean_under_sanitizers` with clang 19 |

**Done when** `tests/run/bit_set` and the ties fuzzer's seed run clean under clang 19's UBSan,
and a `tests/run` program slices an empty list and an empty slice at a start computed at run
time.
