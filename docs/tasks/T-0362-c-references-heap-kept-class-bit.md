---
id: T-0362
title: C++ references to a heap-kept class, and bit-fields of a C++ class
milestone: M7b
status: open
kind: deferral
area: interop
where: `crates/dz_cppimport/src/lib.rs` (`Layout::boxed`); `crates/dz_c/src/wrap.rs` (`Gen::class`, `define_mirror`)
---

**What is left out**, as spec §15.6 says ("Not reached yet"). Each piece is left out of the
import with its reason.

1. **A reference or pointer returned to a class kept on the heap.** A class whose move is
   code, such as one with a `std::string` member or one that keeps its own address, is not
   a C struct of its layout. Instead the Dazzle value holds a pointer to a C++ object on the
   heap (`Layout::boxed`, D-0146). A method returning `Named&` or `Named*`, such as a
   container's `front()` or a parent link, would give Dazzle a pointer to the C++ object
   itself. A Dazzle `&Named` is a pointer to the box that holds that pointer. The two do
   not match.
2. **A bit-field of a C++ class.** A C struct of the same layout cannot place it, because
   C and C++ allocate bit-fields alike only by convention. A C header's bit-fields are
   imported (§15.2). This covers a C++ class's.

**Why deferred.** Neither came up in ImGui or the sdl3 panel. The first matters once a C++
library hands back references to objects it owns that are not trivially movable. Jolt's
`Body&` from `BodyLockWrite` is the likely first case, which T-0010's Jolt proof will meet.

**What it would take.**

1. A second kind of Dazzle reference to an imported class: a "borrowed" handle, the raw C++
   pointer, which methods take as `this` directly. Or a box made around the returned
   pointer that does not own it, so the drop runs no destructor. The second fits ties
   better, since it is a value that borrows from its source. It needs the ties rule for a
   method returning a reference into `self` (§6.7), so that it stays valid only while
   `self` does.
2. Bit-fields read and written through a wrapper per field, `get`/`set`, instead of a C
   field of the mirror.

## Where the code is

| What | Where |
|---|---|
| Which classes are kept on the heap | `Layout::boxed` in `crates/dz_cppimport/src/lib.rs` |
| The C mirror of a class | `Gen::define_mirror` and `Gen::class` in `crates/dz_c/src/wrap.rs` |
| Fields and their layout | `collect_fields` in `crates/dz_cppimport/src/clang.rs` |

**Done when** a `tests/run/cppinterop` class with a `std::string` member has a method that
returns a reference to another of its kind, which the program follows and calls. A class
with `unsigned on : 1` has the bit read and written.
