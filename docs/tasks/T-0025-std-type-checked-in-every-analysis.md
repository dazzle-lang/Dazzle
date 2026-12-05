---
id: T-0025
title: `std` is type-checked in every analysis
milestone: M9
status: open
kind: deferral
area: editor
where: `dz_driver`, `analyse_for` and `check`; `dz_flow::check_files`
---

**`std` is type-checked in every analysis.** Its trees are parsed once per process (`dz_driver::std_tree`), which took a debug-build analysis of `tests/run/hello` from ~75 ms to ~61 ms (release: ~22 ms before). What remains is checking its ~2 200 lines each time, ~40 ms of the debug figure: symbols, the type table and HIR are whole-program, so reusing `std`'s needs the per-module analysis cache §17.2 already asks of M9

**Since then.** Within one process, `std`'s checked layer is kept per thread and reused
(`dz_driver::check`, `dz_check::PreludeLayer`), so the editor checks it once. A `dz build` is
one process, and still checks it every time.

**Ownership is no longer run over `std`** (2026-11-14). `dz_flow::check_files` skips its
bodies, since they are the same in every program and a body is checked against signatures
alone; `dz_flow::check_std` checks them in the test suite instead, with `TRACK_MEMORY` off
and on (`crates/dz_driver/tests/std_ownership.rs`) and with every branch in place
(`crates/dz_flow/tests/flow.rs`, `std_is_ownership_clean`). A release `dz check` of a
benchmark program went from 58–63 ms to 40–46 ms, ownership from 22–26 ms to 5–9 ms.

**Most of what a build spent on `std` is gone** (2026-11-14), release `dz`, `words`, debug:

- **its C++ is no longer emitted every build.** `std` is a module like any other to T-0197's
  reuse: its record names the shared folder its files were compiled from, which is what kept
  it emitted, and it is kept when its sources, the root manifest (which decides its `#if`s),
  its placement and the generic bodies are unchanged and the folder still holds its files.
  Emitting went from 20 ms to 6 ms. *(That was the C++ output. Since 0.4 `std`'s C is
  lowered into pieces kept between builds like any module's (T-0349, `crates/dz/src/reuse.rs`),
  and `std.c`, `std.inst.c` and the runtime are compiled once per user and shared by every
  project (T-0350, `crates/dz/src/shared.rs`, `c_object_dir`).)*
- **its checked layer is not copied.** `dz build` analyses once, so it hands `std`'s layer
  to the analysis (`dz_driver::analyse_once`, `dz_check::check_with`) rather than keeping
  it for a next analysis and copying it out: the type check 16 ms to 12 ms.
- **its files are parsed, and their trees copied, on every core**: 10 ms to 5.5 ms.

Found on the way and fixed, both larger: every build asked the C++ compiler `--version` up to
three times, 15 ms each (now kept per compiler file in the per-user cache); and a stamp that
had to hash an input was never written again, since its text was unchanged, so every build
re-hashed the shared `std`'s objects' inputs, 20 ms (`native::refreshed`).

**Measured again (2026-12-01), release, `tests/run/hello`.** `std` has grown since: checking
its layer is ~38 ms a process now, of which its body pass is ~34 ms and its signatures
~5 ms. `dz check` spent ~95 ms in all: type check ~46 ms (the layer, then copied out of a
cache no second analysis would read), parsing ~13 ms, placement ~11 ms, instantiation
~9 ms, nearly all of it `std`'s.

**Done then:**

- **Every command that analyses once hands the layer over** (`analyse_once`): `check`,
  `placements`, `hir`, `test`, `bench`, `api` and `query`, as `build`, `cpp` and `run`
  already did. `fix` and `rename` analyse again after their edit, and keep it. ~8 ms.
- **A command that makes no C places memory only if it reads it** (`generates_no_code`:
  `check`, `placements`, `hir`, `api`, `query`), through `Analysis::placements`, as the
  editor does. ~11 ms on hello, ~180 ms on the roguelike.
- **…and instantiates for its diagnostics only, leaving `std`'s own instances out**
  (`dz_mono::diagnose_only`), as the editor does (T-0023): those start from `std`'s bodies
  alone and say nothing. ~9 ms.

`dz check` on hello went from ~95 ms to ~80 ms; the roguelike's from ~750 ms to ~600 ms.

**What is left: `std`'s body pass, ~34 ms a process.** Two ways were looked at and neither
built:

- **The checked layer on disk.** Copying a checked layer in memory, which shares its
  `Rc` types, already takes ~8 ms; loading one from disk would allocate every one of them
  afresh, after reading and decoding the file, so it would save perhaps 10–25 ms of the 38,
  for serialisation across some forty types in seven crates (the AST's included, through
  the layer's constants). Not worth it at this size.
- **Not checking `std`'s bodies where nothing reads them** (`dz check`: ownership leaves
  `std` out, placement is not asked, `std`'s instances are left out). One reader remains:
  `dz_mono::called_methods` reads every body, `std`'s included, to decide which methods an
  instance has, and that decides what instantiation walks and so which `DZ0590` it can
  give. Without `std`'s bodies, `dz check` could say less than `dz build` does. Doing it
  needs that set worked out without them (for instance, kept per process from `std`'s own
  calls, which never change): a design of its own.

## Where the code is

| What | Where |
|---|---|
| the analysis pipeline | `crates/dz_driver/src/lib.rs`, `analyse_selecting` |
| `std`'s checked layer, reused per thread: since T-0023's stage 5 the first of a project's layers (`Layer`), kept with the others | `crates/dz_driver/src/lib.rs`, `check`, `layer_keys`; `crates/dz_check/src/lib.rs`, `Layer`, `check_layered` |
| `std`'s parsed trees, per process, on every core | `crates/dz_driver/src/lib.rs`, `std_trees`, `on_every_core` |
| the layer handed over in a one-shot build | `crates/dz_driver/src/lib.rs`, `analyse_once`; `crates/dz_check/src/lib.rs`, `check_with` |
| which commands analyse once, and which make no code | `crates/dz/src/main.rs`, `dz_main` |
| placement and `std`'s instances skipped where no code is made | `crates/dz_driver/src/lib.rs`, `generates_no_code`, `NO_CODE` in `analyse_selecting`; `crates/dz_mono/src/lib.rs`, `diagnose_only` |
| ownership leaving `std` out | `crates/dz_flow/src/lib.rs`, `check_files` and `check_std` |
| `std`'s C kept between builds, and compiled once per user | `crates/dz/src/reuse.rs`, `select`, `Records::store`; `crates/dz/src/shared.rs`, `c_object_dir` |
