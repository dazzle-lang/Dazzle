---
id: T-0010
title: Proof on real libraries: Dear ImGui and Jolt fixtures
milestone: M7b
status: open
kind: feature
area: interop
---

**Where it stands, 2026-12-05.** The ImGui half is done. It is a panel in `examples/sdl3`
([T-0171](T-0171-dear-imgui-controls-in-sdl3-scene.md)), built since D-0146 through the C
output and generated C wrappers, and `every_example_builds` keeps it built. Its overloads
(T-0016) and printf-style variadics (T-0008) are done. **What is left is Jolt.** A probe of
C++ import through the C output, on 2026-12-05, found what Jolt needs that does not cross
yet:

- inheritance ([T-0018](T-0018-inheritance-between-imported-c-classes.md));
- a Dazzle `ContactListener` ([T-0009](T-0009-dazzle-struct-implementing-imported-c-abstract.md));
- static member functions ([T-0357](T-0357-c-static-member-functions-constants-as.md));
- `Vec3`'s operators ([T-0358](T-0358-c-operators-as-dazzle-operator-traits.md));
- nested types ([T-0360](T-0360-c-nested-types.md));
- fields of its own templates, `JPH::Array` and `JPH::Ref`
  ([T-0361](T-0361-c-fields-template-type-function-templates.md));
- references to objects it owns, from `BodyLockWrite`
  ([T-0362](T-0362-c-references-heap-kept-class-bit.md)).

Jolt builds with exceptions off, so [T-0355](T-0355-what-c-exception-becomes-when-it.md) does
not block it. Do those first. What this task then adds is the Jolt fixture, below. The ImGui
table rows stay as the record of what the panel proves.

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
