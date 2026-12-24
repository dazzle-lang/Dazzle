---
id: T-1183
title: A packed C struct is taken for an ordinary one
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (CT-05), and critical. A C struct packed to 2 or 4 bytes, a bitmap's header, was imported
as an ordinary one, so `&b.size` was a reference to a `u32` at a byte no `u32` may be at: undefined in C, and a trap on some
chips. So was one packed to a single byte: the rule that its members have no address (`DZ0706`, T-0383) asked only a C++
header's classes.

## Where the code is

| What | Where |
|---|---|
| whether a header packs a record | `crates/dz_cppimport/src/clang.rs`, `packed`, into `Layout::packed` |
| what of it the checker asks | `crates/dz_check/src/lib.rs`, `StructDef::packed` |
| a packed record that is a handle | `crates/dz_cppimport/src/clang.rs`, `unpackable`, `by_value`, `make_handle` |

**Done** (2026-12-24). `StructDef::packed` is what the layout says, C's or C++'s, to any number of bytes, and an anonymous
`union { … };` whose members the packing moves is looked into. One flag stands for what two did.

A C struct so is still a value: C reads the header's own declaration, so its layout is C's, passed and returned too. Only one
with bit-fields is a handle, since TCC gives `{ uint8_t a; uint32_t b : 5, c : 9; uint32_t d; }` packed to 2 bytes 8 of them
where clang, GCC and MSVC give 10, and Dazzle's sizes are clang's. What holds or returns one by value is left out with it.

**A choice**: every member of a packed struct is refused an address, one that a byte may be at too, as for a C++ class. A
rule by alignment, where a `u8` has an address, could be opened later.

Tests: `tests/run/c_members`, `packed_to_two`; `tests/run/c_members.rs`, `a_member_of_a_packed_c_struct_has_no_address` and
`a_packed_c_struct_with_bit_fields_is_a_handle`.
