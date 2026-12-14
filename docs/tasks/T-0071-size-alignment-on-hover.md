---
id: T-0071
title: Size and alignment on hover
milestone: M9
status: done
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

## Done (2026-12-14)

The first way, with the C the output writes as its input rather than a second model of it.
`dz_c::sizes::layout_of` asks a generator (`Gen::new`, now split out of `lower`, with nothing
read of the program's bodies) for the C of the type and everything it holds, `Gen::c_ty`, and
lays those definitions out by C's rule (`sizes::Reader`): each field at the next multiple of
its alignment, the whole rounded up, `#pragma pack(push, 1)` and `_Alignas` as the mirrored
C++ classes write them. So an allocator's table, a polymorphic struct's `dz_vt`, an owner
arena's slot and a union's tag are where the C puts them, as the editor computes nothing the
output does not write. An imported C struct is laid out as libclang said when the header was
read (`Header::layouts`). A type parameter, `Self` or anything the generator cannot write has
no layout, and says nothing.

Hover shows `size 24, align 8` on a struct, union or enum that is not generic, on a local or a
parameter (a `List<u8>`'s instance), and `offset 8, size 8` on a field of a struct that is not
generic; a field of a generic one shows its type's size where that type is concrete. A
pointer to a trait says it is two words, the value's address and its trait's table, and a
thin trait's, as `^Allocator`, that it is one (T-0605 has the `own` note beside it). Target:
the machine the editor runs on (`Target::host`); a project's target, T-0499's, is not read yet.

`crates/dz/tests/sizes.rs` holds the reader to the C compiler: fifteen run-corpus programs
(unions, trait objects, polymorphic structs, closures, packs, optionals, mirrored C++ classes)
are generated, every struct each file defines is laid out, and the answers are written into
that file as `_Static_assert`s on its size, alignment and each field's offset, which the C
compiler checks: 2,149 types, on gcc and clang. Spec §17.4 item 2 says what hover
shows; the tour's tooling page says it too.

| What | Where |
|---|---|
| The layout of a type, and the reader of C definitions | `crates/dz_c/src/sizes.rs`: `layout_of`, `Reader`, `Layout::field` |
| A generator with nothing read of the bodies | `crates/dz_c/src/lib.rs`: `Gen::new` |
| What hover says | `crates/dz_lsp/src/ide.rs`: `Query::memory_notes`, `size_note`, `pointer_note`, `own_note`, `decl_ref` |
| The reader against C compilers | `crates/dz/tests/sizes.rs` |
| Hover's tests | `crates/dz_lsp/tests/ide.rs`: `hover_on_a_struct_shows_its_size_and_a_field_its_offset` and the three after it |
