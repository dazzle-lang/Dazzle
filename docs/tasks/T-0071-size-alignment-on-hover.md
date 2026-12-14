---
id: T-0071
title: Size and alignment on hover
milestone: M9
status: open
kind: feature
area: editor
---

**What it is.** Hovering a type, or a field, in the editor shows its size and alignment, and
a field's offset: `struct Particle` → `size 32, align 16`, `m_vel: offset 16`. A game
programmer laying out data wants exactly this, and wants offsets most.

**Why it is this way.** Dazzle has no layout model of its own: `T::size` and `T::align`
(and `sizeof`, `alignof`) are emitted as C's `sizeof` and `_Alignof`, and the answer is the C
compiler's. That is deliberate — it is what makes a Dazzle struct ABI-identical to the C
struct it is compiled to, and what lets an imported C header's struct keep its layout. So
the language server, which runs no C compiler, cannot just look it up.

**What it would take.** Three ways, in preference order (rewritten for the C output on
2026-12-05; the C++ output's version preferred libclang, which made sense when a C++ class
layout was involved):

1. **Compute C's layout in `dz_lsp`.** Since D-0145 every Dazzle type becomes a plain C
   struct, union or scalar, and C's layout rule for those is short: each field at the next
   multiple of its alignment, the size rounded up to the largest alignment, per target ABI
   (pointer size, `i64`/`f64` alignment on 32-bit x86). Fast and offline; the risk is a
   target that disagrees, which a test against the C compiler's `offsetof` over the corpus
   catches. Imported C structs with bit-fields or `#pragma pack` would say "unknown".
2. **Ask libclang**, loaded at run time by `dz_cppimport` (`crates/dz_cppimport/src/clang.rs`),
   with `clang_Type_getSizeOf` and `clang_Type_getOffsetOf` over the generated C. Accurate by
   construction, but needs the generated C on disk and libclang installed.
3. Compile a probe translation unit and read it back: accurate, slower, another process.

**A reference to a trait shows that it is two words** (the user's request, 2026-12-14, with
T-0644's `&dyn Trait`): hovering `&dyn Drawable` says "two words: the value's address and
its trait's table", where `&Sprite` is one. Spec §7.6 leans on this ("the editor shows which
is which on hover"). `crates/dz_c/src/dyns.rs`, `trait_object`, is how a pointer to a trait
is recognised. A generic struct shows the size of the instance written (`List<u8>`), not of
its declaration.

Compiler and editor work only, for `docs/log/`.

## Where the code is

| Piece | Location |
|---|---|
| Hover | `crates/dz_lsp/src/ide.rs`, `hover` |
| `T::size`, `T::align` | checked in `crates/dz_check/src/check.rs`; emitted by `crates/dz_c` as `sizeof`/`_Alignof` |
