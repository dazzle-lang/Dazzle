---
id: T-0010
title: Proof on real libraries: Dear ImGui and Jolt fixtures
milestone: M7b
status: done
kind: feature
area: interop
---

**Done, 2026-12-05 (r200).** The ImGui half is a panel in `examples/sdl3`
([T-0171](T-0171-dear-imgui-controls-in-sdl3-scene.md)). The Jolt half is `examples/jolt`:
Jolt 5.7.0 built by its own CMake, a world of a static floor and a dynamic ball, stepped
headless until the ball sleeps, printing where it is. `every_example_builds` runs it and
compares its output with its `expected.txt`, so the whole pipeline is checked on every
platform CI has, from libclang reading Jolt's headers to the C++ wrappers and the link.

It uses Jolt's namespace, constructors, overloads, inherited methods through a template
base (`SetEmbedded()` from `RefTarget<T>`), a class passed as its base, static member
functions, enums, math types by value and their methods, and `keeps` for the calls that
hold what they are given. Its `ContactListener` calls a Dazzle function: by D-0148 a Dazzle
struct does not inherit a C++ class, so `examples/jolt/vendor/layers` derives from it in
C++, as it does Jolt's three layer filters, and forwards to the function and state the
program gives it.

## Where the code is

| What | Where |
|---|---|
| The example, its recipe and expected output | `examples/jolt/` |
| Running an example with an `expected.txt` | `crates/dz/tests/run.rs`, `every_example_builds` |
| A class defined in a later namespace block | `crates/dz_cppimport/src/clang.rs`, `note_definitions` |
| A template instance's members as a base's | `crates/dz_cppimport/src/clang.rs`, `inherited` |
| `const` twins chosen by the receiver | `crates/dz_check/src/check.rs`, `method_by_args`, `receiver_mutable`; `crates/dz_c/src/wrap.rs` (the `const` object) |
| A boxed class passed as its base | `crates/dz_c/src/lower.rs` (the upcast), `crates/dz_c/src/wrap.rs`, `upcast` |
| The defines a CMake package gives its users | `crates/dz/src/native.rs`, `write_usage`; `crates/dz_project/src/cmake.rs`, `USAGE_FILE` |
| The fixture cases for each | `tests/run/cppinterop` (`Keeper`, `Sides`, `Tallied`); `crates/dz_cppimport/tests/import.rs` |

**What is missing.** A `tests/run` fixture for **Dear ImGui** (over raylib or GLFW) and one
for **Jolt**, each built from vendored source the way raylib already is, each a real program
that compiles, runs and is checked against an `expected.txt`.

**Why these two, specifically.** raylib proves the C case, and it proves it well — it is a C
API of plain functions and plain structs, which is the easy half of §15. ImGui and Jolt were
chosen because between them they exercise **every hard thing** in C++ interop, and because
each is a library a real game would actually reach for:

| | ImGui | Jolt |
|---|---|---|
| Overloaded free functions | `Checkbox`, `Combo`, `TreeNode`, `BeginChild` ([T-0016](T-0016-overloaded-free-function-imports-only-its.md)) | some |
| Variadic functions | `Text`, `TextColored`, `LabelText` ([T-0008](T-0008-variadic-c-functions.md)) | — |
| Class hierarchies | backends | shapes, bodies, constraints ([T-0018](T-0018-inheritance-between-imported-c-classes.md)) |
| Abstract classes the user subclasses | render/platform backends | `ContactListener`, `BroadPhaseLayerInterface` ([T-0009](T-0009-dazzle-struct-implementing-imported-c-abstract.md)) |
| Templates | `ImVector<T>` | heavily |
| Namespaces | `ImGui::` | `JPH::` |

So these fixtures are not additional tests on top of the M7b features — they are **the
criterion for M7b**. Each of the rows above is a task that currently gets proven by a
hand-written fixture exercising one thing; a real library is what catches the interactions,
and the interactions are where interop goes wrong.

**What it would take.** The vendoring and build pattern is established — raylib is built from
source through `[cpp.libs]`, which is declarative with no build scripts
([T-0077](T-0077-git-dependencies-pinned-by-lockfile.md) wants to keep it that way) — so the
mechanics are a known quantity. The work is:

1. Vendor each, pinned, with the `[cpp.libs]` recipe to build it.
2. A program per library that uses the hard parts rather than the easy ones: for ImGui, a
   window with a checkbox, a combo and formatted text; for Jolt, a world with a falling body
   and a `ContactListener` of Dazzle's own that records the hit.
3. **Make them checkable without a screen.** ImGui and Jolt both normally need a window, and
   CI has none. Jolt is headless by nature — step the simulation N times and print the body's
   position. ImGui needs its null/dummy backend, or `--frames N`
   ([T-0065](T-0065-checking-game-without-looking-at-it.md)) plus a check on what the draw
   lists contain rather than on pixels.
4. Keep them **off the default test path** if they are slow to build, as `every_example_builds`
   presumably already handles for raylib — a multi-minute Jolt build on every `cargo test`
   would be its own problem.

Until these exist, M7b's features are each proven only against the fixture written for them,
and `docs/testing.md` should say so.
