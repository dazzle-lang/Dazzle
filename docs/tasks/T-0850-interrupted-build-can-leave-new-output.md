---
id: T-0850
title: An interrupted build can leave new output that looks old
milestone: none
status: done
kind: bug
area: build
---

From the audit of 2026-12-22, [AUD-66](../audit-2026-12-22.md#aud-66): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/cbuild.rs`, about line 606

**The program's own objects are done** (2026-12-22, T-0824): `cbuild.rs` removes an object's key
before compiling it. Left: `native.rs`, a library's objects, whose stamp stays while they are
compiled, and `reuse.rs`.

**Done** (2026-12-23). A library's object loses its stamp before it is compiled again
(`run_jobs`, `crates/dz/src/native.rs`), as the program's own objects lose their key and a C++
wrapper its stamp. A module's record goes before the pieces it speaks of are stored
(`Records::write`, `crates/dz/src/reuse.rs`).

The second was more than a wrong link: a build stopped between the two left an edit's C under the
record of the source before it, so undoing the edit ran the edit. Held by
`an_edit_undone_after_a_stopped_build_is_lowered_again` (`crates/dz/tests/reuse.rs`) and
`an_objects_stamp_goes_before_it_is_compiled_again` (`crates/dz/tests/stamp.rs`), each of which fails
without its fix.
