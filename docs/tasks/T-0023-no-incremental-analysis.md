---
id: T-0023
title: No incremental analysis
milestone: M9
status: open
kind: deferral
area: editor
where: `dz_driver/src/lib.rs`, `analyse_selecting` and `ownership_kept`; `dz_flow/src/cache.rs`
---

**What happens now.** Every time the language server settles after a keystroke, it analyses
the **whole project** again: parse, macro expansion, resolve, check, flow. Since 2026-12-01
two of those reuse what the last analysis found (below); the rest still runs whole.

**Why it is this way, and why it was fine for a while.** Invariant 3 — every phase is a pure
function of its input — was written for exactly this, so the caching is possible and
nothing has to be restructured to allow it. A debug-build analysis of `tests/run/hello` is
around 61 ms, of which roughly 40 ms is type-checking `std`'s ~2 200 lines
([T-0025](T-0025-std-type-checked-in-every-analysis.md)); within one process, `std`'s
checked layer is now kept and reused (`dz_check::PreludeLayer`).

**Why a game needs it** (from the readiness review, 2026-09-14). The cost is linear in
project size, so it is not a problem until it is one all at once: a real game is tens of
thousands of lines, and at that point every keystroke pays for every file. The symptom is
not a crash but the editor going from immediate to sluggish, which is the thing that makes
people stop using a language server.

**Measured first (2026-12-01).** On the roguelike (4 300 lines, the largest program), a
release editor analysis spent its time on the passes after type checking, not on parsing or
checking: ownership about 365 ms over 281 bodies (3 to 45 ms each, the tie and home
analyses most of it), placement about as long again, type checking 50 ms, instantiation
35 ms, parsing 15 ms. A per-*module* cache would not have helped much: a game is mostly one
or two modules, and a keystroke changes one body of one of them. So the first stage keys on
the body.

**Stage 1, done (2026-12-01): ownership by body, placement when asked.**

- **Ownership by body.** A body is checked against other functions' signatures alone, so
  its findings depend on its own text and the program's *interface*: every file's text with
  the insides of its function bodies cut out, plus the `#if` flags, the headers imported and
  the root's `type_info`. While the interface is unchanged, a body whose text is unchanged
  is told what it was told before, moved with its text. A finding that points outside its
  own body cannot be moved that way, so a body with one is checked every time. Only the
  editor keeps it (`Mode::Editor`), per thread and per project, holding only the last
  analysis's entries.
- **Placement when asked.** The editor reads placement only for hover (T-0117), so an
  editor analysis leaves it to `Analysis::placements`, which places the program the first
  time something asks and keeps it for that analysis.

A keystroke inside a body of the roguelike went from about 0.6 s to about 140 ms:
ownership 365 ms to 20 ms (280 bodies reused, one checked).

**What is left.**

- **Type checking, ~50 ms, instantiation ~35 ms.** The checker builds symbols, the type
  table and HIR **whole-program**. Checking only the bodies whose text changed needs the
  table and the other bodies' HIR kept from the last analysis with their `SymbolId`s still
  meaning the same thing, which they do while the interface is unchanged: the same key as
  stage 1. That is stage 2, and the next biggest piece.
- **A blank line or a comment between functions** changes the interface as text, so every
  body is checked again. Hashing the interface's tokens rather than its text would fix
  that.
- **Placement** is still whole-program when hover asks; it reads callees' bodies, so it
  cannot be kept by body the way ownership is.
- **The per-module cache** §17.2 describes is still how a module that did not change at all
  (a dependency, `std`) would skip resolution and checking too; with stage 2 it matters
  less, and it is the same splitting [T-0025](T-0025-std-type-checked-in-every-analysis.md)
  needs for `std` between processes.

**Where the code is**

| Piece | Where |
|---|---|
| The per-body cache: `BodyCache`, `key` (file, owner, body text), `interface` (every file with function bodies cut out), moving findings (`moved`, `kept`) | `dz_flow/src/cache.rs` |
| Checking through it: `check_files_cached`, `check_files_with` | `dz_flow/src/lib.rs` |
| The editor's use: `ownership_kept` (the salt: flags, headers, `type_info`), the thread-local `OWNERSHIP`, `ownership_reuse` for tests | `dz_driver/src/lib.rs` |
| Placement when asked: `Analysis::placements`, `placed_later`, `placeable`; read by hover's `sites_of` | `dz_driver/src/lib.rs`, `dz_lsp/src/ide.rs` |
| Tests: `kept_findings_are_what_checking_afresh_finds` (nothing changed, a body grown above another's error, a new error, a declaration added) | `dz_driver/tests/ownership_cache.rs` |
