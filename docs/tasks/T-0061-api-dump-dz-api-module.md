---
id: T-0061
title: An API dump: `dz api <module>`
milestone: M20
status: done
kind: feature
area: llm-tooling
where: `crates/dz_lsp/src/ide/api.rs` (what is collected), `crates/dz/src/api.rs` (asking and printing)
---

**Done, 2026-11-28**: `dz api` (the index), `dz api <module>`, `dz api <name>`
(`File`, `File::open`, `rl::DrawText`, `str`), `dz api search <words>`, `--format=json`,
`--path`. Without a project it answers for `std`. A dependency's private declarations are
left out; the project's own are all listed.

**An API dump: `dz api <module>`.** Prints a module's public surface as compact
Dazzle signatures with their `///` docs — `dz api std`, and for an `import cpp` module,
`dz api rl`. Guessed stdlib names are where models invent the most, and for C/C++ the
model knows the C API but not its Dazzle shape (`^T` versus `&T`, handles, callbacks,
§15.2). Showing it `rl` *as Dazzle* closes that gap. Close to the `dz doc` of §17.3.
