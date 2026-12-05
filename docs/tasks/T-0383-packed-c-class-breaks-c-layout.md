---
id: T-0383
title: A packed C++ class breaks the C layout
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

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
| A record's layout | `crates/dz_cppimport/src/clang.rs`; `Layout` in `lib.rs` |
| The C mirror | `crates/dz_c/src/types.rs`, `crates/dz_c/src/wrap.rs` |

**Done when** the probe prints 3 under clang, GCC and MSVC.
