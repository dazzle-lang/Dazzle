---
id: T-0430
title: A build parses, resolves and type-checks the whole program again after an edit
milestone: none
status: open
kind: deferral
area: driver
where: `dz/src/reuse.rs`; `dz_driver/src/lib.rs`, `analyse_selecting`, `parsed_kept`, `resolve`, `check`
---

What T-0023 left (2026-12-06). T-0023 made the *editor's* analysis incremental: within one
process, a keystroke reuses each unchanged file's parse, each unchanged layer's resolution
and type check, and each unchanged body's checking and ownership. A `dz build` is a new
process each time, and keeps on disk only what comes after the front end: ownership,
instantiation and C lowering are re-run for the modules an edit can affect
(`crates/dz/src/reuse.rs`, T-0197, T-0349). Parsing, macro expansion, resolution and type
checking still run over every module in every build. On the generated 100-module project
(`python3 tools/bench_scale.py generate 100 <dir>`, edit `m099`) a one-line edit's build was
1.53 s on 2026-12-03, of which type checking 0.19 s and placement 0.24 s (placement is
T-0291; emitting C is T-0424).

**Why the editor's caches do not carry over.** They hold `Arc`-shared trees and `Rc`-shared
checked layers in memory. Writing them to disk and reading them back allocates every type
afresh, which T-0025 measured as costing about what checking does (~8 ms to copy `std`'s
layer in memory already). Two directions, neither designed:

- **Keep the parse and resolution per file on disk**, where a record is plain data (tokens
  and names, no shared types), and check every module as now. Saves parsing and resolution
  only: measure them at 100 modules first (`dz build --timings`).
- **A resident process** that a build asks, holding the editor's caches between builds (as
  the language server already does). A design of its own: where it lives, how a build finds
  it, and what happens when two projects or two builds ask at once.

Measure the 100-module edit with `dz build --debug --timings` first, to see what parsing,
resolution and type checking each cost now, before choosing.

Done when a one-line edit's build at 100 modules no longer pays for re-parsing, resolving and
type-checking the modules the edit cannot affect, measured before and after.

## Where the code is

| What | Where |
|---|---|
| What a build keeps on disk between builds | `crates/dz/src/reuse.rs`, `select`, `Records::store` |
| The front end every build runs whole | `crates/dz_driver/src/lib.rs`, `analyse_selecting` |
| The editor's in-memory equivalents: per-file parses, per-layer walks and checks | `crates/dz_driver/src/lib.rs`, `parsed_kept`, `resolve`, `check`, `layer_keys` |
| The scale project | `tools/bench_scale.py` |
