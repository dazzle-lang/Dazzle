---
id: T-0415
title: dz api search finds nothing unless every word matches
milestone: M20
status: done
kind: feature
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 15 of its report.

**What it is.** `dz api search seconds since instant` finds nothing ("nothing says all of
those words"), though `Instant::since` and `Duration::as_secs_f32` are what was wanted.
Every word must match one declaration.

**What it would take.** Compiler work only. When no declaration has every word, show the
ones with the most, saying so ("nothing has all three; these have two"), and match a word
against a name's parts and common abbreviations (`seconds` against `secs`). `dz doc search`
has the same rule and might take the same change.

## Where the code is

| What | Where |
|---|---|
| `dz api search` | `search`, `crates/dz/src/api.rs` |
| `dz doc search` | `search` and `score`, `crates/dz/src/doc.rs` |
| A word's other spellings and a name's parts | `crates/dz/src/words.rs` |
| Tests | `std_is_answered_from_anywhere`, `crates/dz/tests/api.rs`; `search_finds_the_section_that_says_it`, `crates/dz/tests/doc.rs` |
