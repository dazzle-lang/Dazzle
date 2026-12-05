---
id: T-0383
title: A packed C++ class breaks the C layout
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). `Layout::packed` is set where a field, public or not,
sits at a byte its type's alignment would not put it, or the record is aligned less than a
field's type (`packed` in `clang.rs`). A class packed to one byte gets a C struct inside
`#pragma pack(push, 1)` … `#pragma pack(pop)`, which GCC, Clang, MSVC and TCC all read, and
no `_Alignas` (`define_mirror`). One packed otherwise, or packed with bit-fields, is made a
handle after the walk and listed as left out (`unpackable`), since no other packing is said
alike by every C compiler. Found while building: `println!` takes a reference to its
arguments, so the probe's `p.i` was a misaligned `int32_t*` under UBSan; a member of a packed
class has no address now, as a bit-field has none (`DZ0706`, `StructSig::packed`), and a
format argument copies it. The probe prints `1 2 3` under clang with ASan and UBSan, plain
clang and gcc; MSVC was not available here, and the pragma is MSVC's own spelling. Tested by
`Packed` in `tests/run/cpphazards`, `packed_member_address` in
`cpp_interop_hazards_are_refused`, and `members_and_layouts_say_what_c_must_respect`.

**What is wrong.**

```cpp
struct __attribute__((packed)) Packed { char c; int i; int sum() const; };
```

```dz
hz::Packed{ c: 1, i: 2 }.sum()   // the generated C fails: sizeof == 5 asserted, 8 found
```

**The fix.** The importer reads a record's packing (libclang gives its size and each
field's offset) and the C mirror says it: `__attribute__((packed))` for clang and GCC,
`#pragma pack(push, 1)` for MSVC. A packing the mirror cannot say (a mix of alignments) is
left out with its reason.

## Where the code is

| What | Where |
|---|---|
| A record's packing | `crates/dz_cppimport/src/clang.rs`, `packed` and `unpackable`; `Layout::packed` in `lib.rs` |
| The C mirror | `crates/dz_c/src/wrap.rs`, `define_mirror` |
| No address for a packed member | `crates/dz_check/src/check.rs`, `bitfield_name`; `StructSig::packed` in `lib.rs` |

**Done when** the probe prints 3 under clang, GCC and MSVC.
