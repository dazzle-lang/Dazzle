---
id: T-0362
title: C++ references to a heap-kept class
milestone: M7b
status: open
kind: deferral
area: interop
where: `crates/dz_cppimport/src/lib.rs` (`Layout::boxed`); `crates/dz_c/src/wrap.rs` (`Gen::class`, `define_mirror`)
---

**Narrowed 2026-12-05.** The task had a second part, a C++ class's bit-fields, which were
already imported and placed: `tests/run/cppinterop`'s `Packed` writes them from Dazzle and
C++ reads them back, under clang, GCC and MSVC. §15.6 said otherwise, and r197 corrected
it. What is left is the first part.

**What is left out**, as spec §15.6 says ("Not reached yet"), with its reason.

1. **A reference or pointer returned to a class kept on the heap.** A class whose move is
   code, such as one with a `std::string` member or one that keeps its own address, is not
   a C struct of its layout. Instead the Dazzle value holds a pointer to a C++ object on the
   heap (`Layout::boxed`, D-0146). A method returning `Named&` or `Named*`, such as a
   container's `front()` or a parent link, would give Dazzle a pointer to the C++ object
   itself. A Dazzle `&Named` is a pointer to the box that holds that pointer. The two do
   not match.
**Why deferred.** It did not come up in ImGui or the sdl3 panel. The first matters once a C++
library hands back references to objects it owns that are not trivially movable. Jolt's
`Body&` from `BodyLockWrite` is the likely first case, which T-0010's Jolt proof will meet.

**What it would take.**

1. A second kind of Dazzle reference to an imported class: a "borrowed" handle, the raw C++
   pointer, which methods take as `this` directly. Or a box made around the returned
   pointer that does not own it, so the drop runs no destructor. The second fits ties
   better, since it is a value that borrows from its source. It needs the ties rule for a
   method returning a reference into `self` (§6.7), so that it stays valid only while
   `self` does.

## Where the code is

| What | Where |
|---|---|
| Which classes are kept on the heap | `Layout::boxed` in `crates/dz_cppimport/src/lib.rs` |
| The C mirror of a class | `Gen::define_mirror` and `Gen::class` in `crates/dz_c/src/wrap.rs` |
| Fields and their layout | `collect_fields` in `crates/dz_cppimport/src/clang.rs` |

**Done when** a `tests/run/cppinterop` class with a `std::string` member has a method that
returns a reference to another of its kind, which the program follows and calls.
