---
id: T-0824
title: After a C header changes, the program's own C is not compiled again
milestone: M7b
status: done
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-61](../audit-2026-12-22.md#aud-61): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 606

**Done** (2026-12-22): each of the program's own objects has a stamp beside its key, as a library's
objects have (`native::write_stamp`), from the list of headers its compiler writes. The key says
what the stamp cannot, the text and the flags; the stamp says which headers were read, those that
the imported ones include too. It is current when both hold.

`std`'s and the runtime's shared objects have no stamp: a program shares them only when it imports
no header of its own.

A key is removed before its object is compiled again, which is this file's part of T-0850.

Checking the stamps costs an edit of `examples/roguelike` about 20 ms on Windows with TCC, a release
`dz` before and after, 12 builds each: 65 ms to 84 ms in the C compiler phase. The whole build,
about 1.9 s, did not measurably change.

`the_programs_c_is_compiled_again_when_a_c_header_changes` in `crates/dz/tests/headers.rs`: a
macro's value, and an inline function's body in a header that only another header includes.
