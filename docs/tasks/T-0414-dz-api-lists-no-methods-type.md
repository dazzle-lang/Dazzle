---
id: T-0414
title: dz api lists no methods a type gets from a built-in trait, and ranks a header's constants above std
milestone: M20
status: open
kind: bug
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 14 of its report.

**What it is.** `dz api f32` lists only `implements Format` and its `format`. The methods
`f32` has through `std::Float` (`sin`, `tan`, `min`, `max`, `clamp`, …) are not shown. And in
a project that imports a large header, `dz api search sin` ranks GL's constants above
`std::Float::sin` (in a project with no header, `Float::sin` comes first). `dz api search
tangent` finds nothing, since nothing in `tan`'s doc says the word.

**Why it matters.** `dz api` is how an agent learns the library offline (M20). The agent
found the math methods by grepping examples.

**What it would take.** Compiler work only. Collect a built-in type's implementations
however they are written (a `std` `impl Float for f32`, or one the compiler supplies) into
`traits`, and list each trait's methods under the type. Rank `std` and the project's own
declarations above an imported header's when scores tie, or a header's constants below
functions. Doc comments on `Float`'s methods that say what they compute in words ("tangent").

## Where the code is

| What | Where |
|---|---|
| The listing and search | `crates/dz/src/api.rs` (`traits`, `search`) |
