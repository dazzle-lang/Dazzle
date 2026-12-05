---
id: T-0399
title: A packed class's class or array member reaches C++ misaligned
milestone: M7b
status: open
kind: bug
area: interop
---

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
| `StructSig::packed` | `crates/dz_check/src/lib.rs` |
| The packed C struct | `crates/dz_c/src/wrap.rs`, `#pragma pack` in the mirror |
| A probe to extend | `tests/run/cpphazards` (a `Packed` class), `cpp_interop_hazards_are_refused` in `crates/dz/tests/run.rs` |

**Done when** both forms above are refused with `DZ0706` and the copy-out form runs clean
under UBSan.
