---
id: T-0691
title: raylib's binding is a repository of its own, dazzle-lang/raylib, fetched with git
milestone: M7b
status: done
kind: feature
area: interop
---

**The user's call (2026-12-15):** "Raylib is not supposed to have a native binding built-in
the library. It should be a repo for each binding, like any library does. Which can be
included in any project as a git dependency or downloaded into the project. That's simply a
module." Until then the binding was `bindings/raylib` in this repository, which a program
outside it could not reach, so the agents' guide still imported the header directly.

## Done (2026-12-15)

- **[`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib)**, public, tagged `v0.1.0`
  (commit `e4271bf`): the binding as it was here, with a README of its own (how to depend on
  it, what is reviewed, how to review more and to regenerate with `dz bind native --out .`,
  checked to change nothing), MIT as Dazzle is. Programs write `rl = { git =
  "https://github.com/dazzle-lang/raylib", version = "0.1.0" }`.
- `examples/raylib` and `examples/breakout` depend on it so; their `dazzle.lock` pins its
  commit beside raylib's. Both build, and breakout for the web.
- The agents' guide's raylib section is that one line and the program in Dazzle's spelling,
  `rl::draw_text`, which is `examples/raylib`'s; `the_guide_names_only_what_exists` holds
  both to the example.
- `bindings/` is gone. `the_raylib_binding_checks_and_passes_its_tests` holds the binding,
  at the commit `examples/raylib` pins, to `dz check` (review warnings alone) and `dz test`,
  since a change to `dz` is what would break it; it and the web test find the checkout
  through `dz_project::fetch::checkout_dir`.
- Spec §15.2 says a binding is published as any module is; the site's interop page shows
  the dependency.

**Not done:** the binding's repository has no CI of its own yet: it needs a `dz` newer than
0.4.1 (`#[review]`, `export`), so it would build `dz` from this repository's `master`.

## Where the code is

| What | Where |
|---|---|
| the binding | `https://github.com/dazzle-lang/raylib`, checked out beside this one as `../raylib` |
| its test here | `the_raylib_binding_checks_and_passes_its_tests`, `crates/dz/tests/run.rs` |
| a fetched checkout's folder | `checkout_dir`, `crates/dz_project/src/fetch.rs` |
| the guide | `docs/agents/write-a-program.md`, "A window and drawing: raylib" |
