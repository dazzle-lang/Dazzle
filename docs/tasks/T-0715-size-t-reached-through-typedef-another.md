---
id: T-0715
title: A size_t reached through a typedef of another name is imported as u64, not usize
milestone: none
status: done
kind: bug
area: interop
---

Found drafting cgltf's binding (2026-12-16). cgltf declares `typedef size_t cgltf_size;` and
every count and index of its API is a `cgltf_size`. The import maps a typedef by its name
when the name is `size_t`, `ptrdiff_t` or one of their kin, and by its canonical type
otherwise, so `cgltf_size` became `unsigned long`: a `u64` on 64-bit Linux and macOS, a
"C `long`" the draft's review notes warn about, and wrong on Windows, where it is
`unsigned long long`, and on the web, where `size_t` is 32 bits. The same holds for a
typedef of `int64_t` or `uint32_t` under another name: the fixed width its name says was lost
for the canonical type's, which on Linux is a `long` that varies.

**What to do.** Where a typedef's own name says nothing, follow it to the type it names,
when that is itself a typedef: `cgltf_size` is then `size_t`, a `usize`, and a typedef of
`int64_t` an `i64`. A test in `crates/dz_cppimport/tests/import.rs` beside
`a_size_t_reached_through_a_using_declaration_is_usize`.

## Where the code is

| What | Where |
|---|---|
| A typedef mapped by its name or its canonical type | `crates/dz_cppimport/src/clang.rs`, `map_type`'s `CXType_Typedef` arm, `size_type` and `fixed_width` |
| The test of `size_t` by another path | `crates/dz_cppimport/tests/import.rs`, `a_size_t_reached_through_a_using_declaration_is_usize` |
