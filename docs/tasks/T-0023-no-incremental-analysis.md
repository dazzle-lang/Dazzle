---
id: T-0023
title: No incremental analysis
milestone: M9
status: open
kind: deferral
area: editor
where: `dz_driver/src/lib.rs`, `check` and `ownership_kept`; `dz_check/src/reuse.rs`; `dz_flow/src/cache.rs`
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

**Stage 2, done (2026-12-01): type checking by body.** The checker's first three passes
(type parameters, trait references, signatures) still run whole; they read the interface
alone, so they number symbols, implementations and generic parameters the same every time
it is unchanged. The fourth, bodies, now goes through one function, `function_body`, which
for the editor puts back what checking the same text made before instead of checking it:
the HIR body, its diagnostics, and the `T?`s written in it (checked after every body, once
every `impl` is known). Each is kept with its spans counted from the body's start, and moved
to where its text now is. A body with anything pointing outside its own text is not kept.
Measured first: the body pass was about 40 of the 50 ms an editor's type check took on
the roguelike. A keystroke inside a body went from about 140 ms to about 105 ms, type
checking 50 ms to 17 ms; all 220 of its function bodies are kept, and an editor analysis
with everything kept says exactly what one with nothing kept says, all 1 203 bodies and
every diagnostic, after edits in two files.

Found on the way: a function a macro wrote has the invocation as its body's place, and the
invocation also says what its signature is, so cutting it out of the interface would hide
a change to the signature. Only a block written in the file (its text starts with `{`) is
cut now, in both stages (`dz_check::reuse::hash_cut`).

**Stage 3, done (2026-12-01): the interface as tokens, and `std`'s instances left out.**

- **The interface is hashed as tokens** (`hash_cut`), so a blank line, a comment, a doc
  comment or indentation between functions changes nothing, and every body is still put
  back. A newline is a token, since it ends a statement, so a run of them counts as one.
  Nothing kept depends on where the interface's text lies, since a kept body points only
  inside its own text. `std`'s files never change and are hashed as text.
- **Instantiation leaves out `std`'s own instances in the editor.** The editor reads it only
  for its two diagnostics (`DZ0536`, a runaway instantiation; `DZ0590`, a value built at a
  default its type does not have). `std`'s module's instances start from its own bodies
  alone, so they are the same in every analysis: 9 of instantiation's 33 ms on the
  roguelike. A `std` generic at one of the program's types is the program's module's
  instance, and is still found.

**What is left.**

- **Instantiation of the program's own modules, ~24 ms**, now the biggest phase of a
  keystroke, then the signature passes (~17 ms), parsing (~12 ms) and resolution (~8 ms).
  For its diagnostics the editor needs only which instances are reached and whether each
  builds a default it cannot, not the concrete copy of every body it makes for codegen: a
  walk that substitutes as it reads, without copying, is the next step.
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
| Type checking by body: `BodyReuse`, `Session` (`reuse`, `keep`), `key` (file, owner, the function's text), `interface` and `hash_cut` (every file's tokens, with written function blocks, doc comments and repeated newlines left out) | `dz_check/src/reuse.rs` |
| `std`'s own instances left out of the editor's instantiation: `instantiate` in `analyse_selecting` | `dz_driver/src/lib.rs` |
| Every function body checked through one place, `function_body`; `check_from_reusing`, `Ctx::reuse` | `dz_check/src/check.rs`, `dz_check/src/lib.rs` |
| Moving a kept body and its findings: `Body::spans`, `Body::relocate`, `Hir::last`; `Diagnostic::places`, `Diagnostic::relocated` | `dz_hir/src/lib.rs`, `dz_diag/src/lib.rs` |
| The editor's use: `check` (type checking) and `ownership_kept`, both salted by `editor_salt` (flags, headers, `type_info`) and kept per project in the thread-local `KEPT`; `editor_reuse` and `forget_editor_caches` for tests | `dz_driver/src/lib.rs` |
| Placement when asked: `Analysis::placements`, `placed_later`, `placeable`; read by hover's `sites_of` | `dz_driver/src/lib.rs`, `dz_lsp/src/ide.rs` |
| Tests: `kept_bodies_are_what_checking_afresh_makes` (nothing changed, a body grown above another's error, an ownership error and a type error typed, a `T?` in a body, a blank line, comment and doc comment between functions (all kept), a signature changed and a declaration added (none kept)): every diagnostic and every body's tree against an analysis with nothing kept | `dz_driver/tests/editor_caches.rs` |
