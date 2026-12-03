---
id: T-0349
title: The C build lowers only the modules an edit can affect
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** The second of T-0348's three steps toward the C++ build's reuse. The C++
build re-runs ownership, instantiation and emission only for the modules an edit can affect
(`reuse.rs`, T-0197); the C build does all three for the whole program every build. Since
T-0348 a module's C is a pure function of its own inputs, so an edit compiles one file; what
is left is the work before the compiler. On the 100-module project (`tools/bench_scale.py`)
a one-line edit's debug build (3.0 s) spends ownership 0.46 s, instantiation 0.26 s and
emitting C 1.4 s, of which lowering is 0.89 s and putting the files together 0.42 s
(measured 2026-12-03). The C++ build's same edit spends 0.08 s there.

**The design** (worked out 2026-12-03, not built):

- **Lowering makes named pieces**, kept apart from putting files together: functions (own,
  instance, copied inline), helpers made per type (copied or the glue's), trait tables,
  statics, types, string literals and locations. Files are then put together from pieces
  alone, the glue in an order fixed by names rather than by lowering's.
- **A record per module**: the pieces its own functions reach, closed over the identifiers
  their texts name, and a fingerprint of what other modules' C reads of it beyond its
  signatures. A build lowers the modules `reuse.rs`'s selection chooses, takes the others'
  pieces from their records, and puts every file together from the union; instances change
  hands between modules then without lowering anything.
- **What only lowering knows**: a function's out form (`lower::out_kind`, which reads its
  body), whether it takes a result placement, and the text of the bodies copied into callers
  (`#[inline]`, and in an optimised build those `copied_body` picks). When a lowered
  module's fingerprint differs from its record, the kept modules above it are lowered too,
  after instantiating again for them, as `emit_reusing` does for C++ when instances change
  hands.
- **`request` lowers a body only for a chosen module**; for the others it records the body,
  which a call reads, and leaves the text to the record. Bodies made on demand (a `const`'s
  value, a field's default, `drop` and `copy`) must be decided first: always asked for, as a
  module's own, or held to the interface, so a record is never missing one.
- A program that reads the type table is lowered whole, as the C++ build does.
- `DZ_INCREMENTAL=verify` lowers the whole program too and fails on any difference;
  `crates/dz/tests/incremental.rs` runs through C.

**Putting the files together** may need the same treatment once lowering is gone: 0.42 s
for 100 modules, mostly scanning texts for identifiers.

**Done when** the 100-module project's one-line edit lowers only the edited module,
`verify` holds over the edit corpus, and the benchmarks keep their speed.

## Where the code is

| What | Where |
|---|---|
| Lowering, the pieces, putting files together | `crates/dz_c/src/lib.rs` (`emit`, `Gen::request`, `request_modules`, `split_helpers`) |
| Out form, copied bodies | `crates/dz_c/src/lower.rs` (`out_kind`), `crates/dz_c/src/lib.rs` (`copied_body`, `Gen::function`) |
| Types | `crates/dz_c/src/types.rs` (`Types::section`) |
| Statics | `crates/dz_c/src/glue.rs` (`static_place`) |
| Which modules an edit affects, records, the C++ loop | `crates/dz/src/reuse.rs`, `crates/dz/src/main.rs` (`emit_reusing`) |
| The C build | `crates/dz/src/cbuild.rs` |
| The edit corpus | `crates/dz/tests/incremental.rs` |
