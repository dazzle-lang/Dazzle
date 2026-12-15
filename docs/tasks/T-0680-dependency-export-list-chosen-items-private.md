---
id: T-0680
title: A dependency's export list: chosen items of a private dependency, seen by dependents under the module's name
milestone: M2
status: done
kind: feature
area: language
---

Build D-0174: `export = ["Color", "DrawText"]` on a dependency exports those declarations of
a private dependency, which dependents reach under the module's name. A binding for a C library
(T-0679) needs it to put the library's types in its interface without handing over the library.

## Done

2026-12-15. The manifest reads `export` on every kind of dependency, as it reads `flags`
(`Dependency::export`, `CppDep::export`, `ViaDep::export`). The resolver checks each entry
once the dependency's own names are known, so an export may be exported again, and keeps the
accepted ones in `ModuleNames::exported`. `Resolution::lookup` falls back to them, so
`module::Name`, `open`, `[names]` and `via` all see them. `Resolution::module_items` lists
a module's own and exported names, for completion in the editor and for "did you mean".
`DZ0311` lets an exported type through, and its help offers `export` before `pub = true`.

Tests, in the `opened` pair (`crates/dz_driver/tests/opened.rs`):
- `opened` gains `wrapper`, which exports `hidden`'s `Handle` and `geo`'s `area` and puts
  `Handle` in a `pub` signature. `src/exported.dz` returns, builds and calls them as
  `wrapper::`, clean.
- `opened_errors` gains `badexport`, with a misspelt entry (`DZ0301`) and one the module
  declares itself (`DZ0302`), and `src/exports.dz` using a name not exported (`DZ0301`).
- The help test checks `DZ0311` offers `export = ["Handle"]`.

A probe with a C library's `Color` and `draw` exported, used from a program through the
binding, built and ran.

## Where the code is

| What | Where |
|---|---|
| `export` read from a dependency | `crates/dz_project/src/lib.rs`, `name_list` and the dependency loop |
| each entry checked, and the accepted ones kept | `crates/dz_resolve/src/lib.rs`, `export_names`, `ModuleNames::exported` |
| names a dependent sees, exports included | `Resolution::lookup`, `Resolution::module_items` |
| `DZ0311` and its help | `crates/dz_resolve/src/walk.rs`, `check_exported` |
| the rule | spec §3.2, "Exporting part of a dependency"; D-0174 |
