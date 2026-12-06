---
id: T-0413
title: DZ0514 comparing a C enum with an integer does not offer the enumerator's untyped constant
milestone: M20
status: done
kind: feature
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 6 of its report.

**What it is.** A C enum's enumerators are also untyped integer constants at the header's
scope (§15.2, D-0038), so `ev.type == sdl::SDL_QUIT` compares a `u32` field with no cast.
The agent wrote `sdl::SDL_EventType::SDL_QUIT`, got DZ0514, "cannot compare `u32` with
`EventType`", whose help says "cast one side", and wrote `as u32` at every comparison.

**What it would take.** Compiler work only. When one side of DZ0514 (and DZ0501 for an
argument) is a variant of an enum imported from C and the other an integer, the help names
the constant: "`sdl::SDL_QUIT` is the same value as an untyped integer". A `dz fix` edit to
it. A test with a C enum in `tests/run` or the importer's tests.

## Where the code is

| What | Where |
|---|---|
| DZ0514 | `crates/dz_check/src/check.rs`, "cannot compare" |
| DZ0501 | `expect`, `crates/dz_check/src/check.rs` |
| The constant and its edit | `c_enumerator_constant`, `with_c_enumerator_constant`, `crates/dz_check/src/check.rs` |
| Test | `a_c_enumerator_compared_with_an_integer_is_its_constant`, `crates/dz/tests/fix.rs` (a C header, so not `tests/errors`) |
