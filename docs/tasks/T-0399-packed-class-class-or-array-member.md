---
id: T-0399
title: A packed class's class or array member reaches C++ misaligned
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-14, not quite as the fix below says.** A method call on a packed member is
refused with `DZ0706` (`refuse_unaddressable_receiver` in `check.rs`), and the help says to
copy the member into a local. An index into a packed array member is **not** refused. The
C reads it as `o.xs.v[i]`, a direct subscript that C compilers read and write correctly in
a packed struct, and so is a `for` over one. What took a misaligned address was a reference
to the element, `&o.xs[1]`, and a format argument, which takes one (`int32_t* arg_ =
&o.xs.v[1]`). `bitfield_name` now follows a place down through fields and indexes taken by
value, so `&` refuses an element of a packed array member, and a member of a packed class
member (`&o.nested.v`), with `DZ0706`. A format argument copies them, as it copies a
bit-field. Refusing the index would have left no safe way to read the array: a whole C
array member cannot be copied out (`DZ0707`, T-0019). The generated C of the probe has no
`&o.` left. `cpp_interop_hazards_are_refused` has the refused and the allowed forms, and
`tests/run/cpphazards` runs the allowed ones. A UBSan run of the old checker on the probe
reported nothing: the struct is only byte-aligned, so whether its members land misaligned
depends on where the stack puts it. The refusal rests on C's rule, not on that run.

**Needs no input.** Found 2026-12-05 by the agent that closed T-0383. A class C++ packs to
one byte is now a C struct under `#pragma pack(push, 1)`, and `&` of one of its members is
refused (`DZ0706`), as is a format argument, which takes `&`. Two other paths still hand
C++ a member's address, which may be misaligned:

```cpp
#pragma pack(push, 1)
struct Inner { int v; int get() const { return v; } };
struct Outer { char c; Inner in; int xs[2]; };
#pragma pack(pop)
```

```dz
let o = hz::Outer{ c: 1, in: hz::Inner{ v: 2 }, xs: [3, 4] }
o.in.get()        // `this` is &o.in, at offset 1: UBSan, misaligned
o.xs[1]           // indexing takes the array's address, an int* at offset 1
```

**The fix.** Treat a method call on a packed class's member, and an index into one of its
array members, as taking the member's address: refuse it with `DZ0706`, whose help says to
copy the member out first (`let inner = o.in`, then `inner.get()`). A read of the whole
member by value stays allowed. The check that refuses `&` is the place to widen.

## Where the code is

| What | Where |
|---|---|
| `&` of a packed member refused (`DZ0706`) | `crates/dz_check/src/check.rs`, the `packed` checks near the bit-field ones |
| Which places have no address | `bitfield_name` in `check.rs`, which follows fields and indexes by value |
| A method call's receiver | `refuse_unaddressable_receiver`, called from `call` in `check.rs` |
| A format argument copies such a place | `check_format_args` in `check.rs`, the `bitfield_name` match |
| `StructSig::packed` | `crates/dz_check/src/lib.rs` |
| The packed C struct | `crates/dz_c/src/wrap.rs`, `#pragma pack` in the mirror |
| A probe to extend | `tests/run/cpphazards` (a `Packed` class), `cpp_interop_hazards_are_refused` in `crates/dz/tests/run.rs` |

**Done when** both forms above are refused with `DZ0706` and the copy-out form runs clean
under UBSan.
