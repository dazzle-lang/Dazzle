---
id: T-1646
title: A reload lowers again functions that no edit reached
milestone: none
status: done
kind: bug
area: build
filed: 2027-01-01
---

A program of 40 lines over the `raylib` binding had all of the program, the binding and `std` lowered on each reload of `dz dev`: 2,762
functions, for a change in one of three lines.

Medians in ms of 12, one line changed, no window opened, on a quiet Windows machine at full speed (`dz dev --builds`, in turns):

| Step | before | after |
|---|---|---|
| placement | 30 | 24 |
| ownership | 15 | 5 |
| instantiate generics | 16 | 0 |
| lower | 75 | 5 |
| C libraries | 12 | 12 |
| link | 17 | 15 |
| cranelift | 10 | 10 |
| build stamp | 14 | 8 |
| **the whole build** | **235** | **110** |

What a reload takes in all has the swap on top of it, and a session that Windows slows has about twice these times. A build from nothing takes
what it did. `tools/bench_reload.py`, whose projects have no binding, from the file saved to the new code running: 165 ms to 151 for 1 module, 200 to
171 for 10, 343 to 342 for 50. Not measured on Linux or macOS, where nothing of it differs.

There were four reasons, each alone enough for most of it:

- **What is kept of a function used as a value** is its type, as text for the next build to read (`notes.rs`). A function with a clause in its
  signature, as the binding's `load_data` with its `in size`, had none that could be said, and then the whole program is lowered. The clauses are
  shown to the user only inside the type arguments of a struct, so only there do they count now.
- **Two modules had one record.** An imported header's module has the name of its library, and most bindings have that name too. The
  second's record took the place of the first's, so the binding had changed in every build, and with it every body was placed.
- **The statics of every module** are made and dropped by the code of each build. What those of a module not lowered need was not asked for,
  which was seen once lowering was over, and it was done again with every instance of the program made.
- **`std`'s own instances** were made in each build and used by none: 15 ms. What a build takes from a module it does not lower is asked for
  where it is used, `std`'s too now. An allocator's methods are also, as a value of one holds their table. Where a whole lowering is needed after all,
  as the C backend's first build has, every instance is made for it.

How it is held: `a_reload_lowers_only_what_changed` (`crates/dz/tests/incremental.rs`) counts the functions lowered, 7 for its edit, over a binding
with all of it; `DZ_INCREMENTAL=verify` says the count. `tools/fuzz_incremental.py`, over 300 projects and 4,250 edits in three of its ways and
99 projects more by the C backend, found no build in place that differs from one from nothing by this change. It found T-1647 and T-1648, both older.

## Left

**Placement, 24 ms**, is the most now. It asks of every function of the program whether a parameter stays in the call, and writes out what it
decided of every generic body to see whether that is as it was. T-1616 has the same.

## Where the code is

| What | Where |
|---|---|
| the note of a type | `crates/dz_c/src/notes.rs`: `say` |
| a module's record and its name | `crates/dz/src/reuse.rs`: `name_of` |
| what is asked of the modules left out | `crates/dz_mono/src/lib.rs`: `seed_statics`, `visit_allocator`, `left_out` |
| the modules instantiated | `crates/dz_driver/src/lib.rs`: `instantiate` |
| the rounds of lowering, and the count | `crates/dz/src/cbuild.rs`: `Lowerer::run` |
