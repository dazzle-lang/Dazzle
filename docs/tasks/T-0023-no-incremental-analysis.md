---
id: T-0023
title: No incremental analysis
milestone: M9
status: open
kind: deferral
area: editor
where: `dz_driver/src/lib.rs`, `check` and `ownership_kept`; `dz_check/src/reuse.rs`; `dz_check/src/lib.rs`, `check_layered`; `dz_project/src/lib.rs`, `order_in_layers`; `dz_flow/src/cache.rs`
---

**What happens now.** Every time the language server settles after a keystroke, it analyses
the **whole project** again: parse, macro expansion, resolve, check, flow. Since 2026-12-01
two of those reuse what the last analysis found (below); the rest still runs whole.

**Why it is this way, and why it was fine for a while.** Invariant 3 — every phase is a pure
function of its input — was written for exactly this, so the caching is possible and
nothing has to be restructured to allow it. A debug-build analysis of `tests/run/hello` is
around 61 ms, of which roughly 40 ms is type-checking `std`'s ~2 200 lines
([T-0025](T-0025-std-type-checked-in-every-analysis.md)); within one process, `std`'s
checked layer is now kept and reused (`dz_check::Layer`), and since stage 5 so are a
project's headers and dependencies.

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

**Stage 4, done (2026-12-01): instantiation keeps what `std`'s templates asked for.**
Measured first, on the roguelike's own modules (~22 ms): copying template bodies at their
arguments ~10 ms (about half of it the clone, half the substitution), walking the copies
~7 ms, of which resolving which `impl` a call reaches ~5 ms. The editor needs neither the
copies nor, for a `std` template, the walk: `std`'s templates never change, and the table
does not while the interface does not, so a walk of `std`'s `List` at the program's
`Actor` asks for the same instances every time. In the editor (`dz_mono::diagnose_only`) no
copy is kept, and each walk of a `std` template that said nothing is recorded as what it
asked for, in order (`Memo`, `Asked`); next time that is asked again instead
(`Worklist::walk`, `ask`). A walk that said something is made again, so its diagnostic sits
where the program now is. What was asked for is also found by its symbol before any type
is compared (`requested_by`), rather than by scanning every request. A keystroke's
instantiation went from ~24 ms to ~10 ms, 1 232 walks replayed and none made; an editor
analysis with everything kept says exactly what one with nothing kept says, and its
instantiation says exactly what a build's does.

With the four stages, a keystroke inside a body of the roguelike costs ~95 ms, from ~0.6 s:
type checking ~20 ms (the signature passes, whole), ownership ~20 ms (the edited body),
parsing ~12 ms, instantiation ~10 ms, resolution ~8 ms, manifests and headers ~11 ms.

**Stage 5, done (2026-12-01): modules in layers, and headers not read again.** Measured
first on `examples/sdl3`, whose root imports SDL3, glad and ImGui: a keystroke ~105 ms, of
which checking whether SDL3's headers had changed ~38 ms, manifests ~18 ms, type checking
~26 ms, most of it the signature passes over the headers' thousands of declarations.

- **Module layers.** `dz_project` now numbers the modules so each layer is a prefix:
  `std` and its headers, then every imported header (C declarations, depending on
  nothing), then every other module after its dependencies, then the root
  (`order_in_layers`, `Workspace::layer_ends`). Before, a project's headers came after its
  own modules, so a declaration added to the root renumbered every one of SDL3's names. The
  checker always checks layer by layer, every pass over one layer before the next begins
  (`check_layered`), in a build too, so a layer kept is exactly what checking its modules
  there makes. `std`'s layer, which was the only one (`PreludeLayer`), is now one `Layer`
  among them. The editor keeps each layer under a key of everything its modules are made
  of (`layer_keys`: names, manifests, dependencies, `#if` flags, every file's path and
  text, and for a header, which import it is), and starts from the deepest that matches.
  A layer whose modules changed since the last analysis is being edited, and is not kept:
  copying one out costs about what checking `std` does, and the next keystroke would change
  it again. It is kept again once an analysis finds it as the last one left it (`SEEN`).
  The first version told "being edited" by a layer that was missing, and since dropping one
  makes it missing, kept it on every other keystroke: 11 ms each, until
  `a_layer_being_edited_is_not_kept`.
- **Headers not read again.** On Windows, asking a file for its size and time opens it, and
  SDL3's import reads 259 files: checking whether any changed now lists each folder once
  (`dz_cppimport::clang::unchanged`). A header whose import is the same `Arc` as last time
  has the same text, so it is added to the source map shared, not read, copied and indexed
  again (`kept_text`, `SourceMap::add_shared`). ~38 ms to ~6.5 ms.
- **A recipe source with no wildcard is one existence check** (`glob_entries`): as a
  pattern, an absolute path was walked a folder at a time from the drive's root. Manifests
  ~18 ms to ~5.5 ms.

A keystroke on SDL3 went from ~105 ms to ~53 ms; on the roguelike from ~95 ms to ~70 ms,
whether the edit is in the root or in its `rogue` dependency (type checking ~15 ms either
way). Of type checking's ~15 ms, ~11 ms is copying the kept layer out: the check builds on
it in place, and the kept one must stay as it was. An editor analysis starting from kept
layers says exactly what one with nothing kept says, after an edit to the root, to a
dependency, and with an imported C++ header (`kept_layers_are_what_checking_afresh_makes`).

**What is left.** The editor's side is done: what a keystroke re-does whole now is the
cheap part, and the expensive passes redo only the edited body. A build keeps records on
disk and re-runs ownership, instantiation and C lowering only for the modules an edit can
affect (`crates/dz/src/reuse.rs`; for the C output, T-0349, 2026-12-03), but parsing,
resolution, type checking and placement still run whole in every build: on the 100-module
project a one-line edit's build is 1.53 s, of which placement 0.24 s and type checking
0.19 s (T-0349). Keeping the type checker's caches on disk between builds runs into what
T-0025 found: a checked body is made of `Rc`-shared types, and loading them back costs about
what checking them does. (Checked against the code 2026-12-05.)
- **Copying a kept layer out**, ~11 ms of a keystroke. Avoiding it needs a table and HIR
  the check can add to without changing what a kept layer holds (shared, persistent
  structures, or a check that can be rolled back to a layer's end): a design of its own.
- **Parsing (~15 ms) and resolution (~8 ms)** still run over every module. A layer kept
  means its modules' checking is skipped, not their parsing or resolution.
- **Placement** is still whole-program when hover asks; it reads callees' bodies, so it
  cannot be kept by body the way ownership is.

**Where the code is**

| Piece | Where |
|---|---|
| The per-body cache: `BodyCache`, `key` (file, owner, body text), `interface` (every file with function bodies cut out), moving findings (`moved`, `kept`) | `dz_flow/src/cache.rs` |
| Checking through it: `check_files_cached`, `check_files_with` | `dz_flow/src/lib.rs` |
| Type checking by body: `BodyReuse`, `Session` (`reuse`, `keep`), `key` (file, owner, the function's text), `interface` and `hash_cut` (every file's tokens, with written function blocks, doc comments and repeated newlines left out) | `dz_check/src/reuse.rs` |
| `std`'s own instances left out of the editor's instantiation: `instantiate` in `analyse_selecting` | `dz_driver/src/lib.rs` |
| Instantiation for diagnostics only, with `std`'s walks kept: `diagnose_only`, `Memo`, `Asked`, `Worklist::walk` and `ask`; the four places a walk asks (`want`, `want_method`, `impl_wanted`, `impl_method_wanted`); `requested_by` | `dz_mono/src/lib.rs` |
| The editor's use: `instantiation_kept`, keyed on `BodyReuse::interface`; `editor_instantiation_reuse` for measuring | `dz_driver/src/lib.rs`, `dz_check/src/reuse.rs` |
| Every function body checked through one place, `function_body`; `check_from_reusing`, `Ctx::reuse` | `dz_check/src/check.rs`, `dz_check/src/lib.rs` |
| Moving a kept body and its findings: `Body::spans`, `Body::relocate`, `Hir::last`; `Diagnostic::places`, `Diagnostic::relocated` | `dz_hir/src/lib.rs`, `dz_diag/src/lib.rs` |
| The editor's use: `check` (type checking) and `ownership_kept`, both salted by `editor_salt` (flags, headers, `type_info`) and kept per project in the thread-local `KEPT`; `editor_reuse` and `forget_editor_caches` for tests | `dz_driver/src/lib.rs` |
| Modules numbered in layers: `order_in_layers`, `Workspace::layer_ends` | `dz_project/src/lib.rs` |
| Checking layer by layer: `Layer`, `check_layered`, `check_keeping`, `Keep`, `Ctx::snapshot` and `restore` | `dz_check/src/lib.rs` |
| The layers kept: `check`, `layer_keys`, `LAYERS`, `SEEN`, `kept_layer_ends` for tests | `dz_driver/src/lib.rs` |
| Headers not read again: `unchanged` (a folder listed once); `kept_text`, `keep_text`; `SourceMap::add_shared`, `SourceFile::shared` | `dz_cppimport/src/clang.rs`, `dz_project/src/lib.rs`, `dz_span/src/lib.rs` |
| A recipe source with no wildcard: `glob_entries` | `dz_project/src/lib.rs` |
| Placement when asked: `Analysis::placements`, `placed_later`, `placeable`; read by hover's `sites_of` | `dz_driver/src/lib.rs`, `dz_lsp/src/ide.rs` |
| Tests: `kept_bodies_are_what_checking_afresh_makes` (nothing changed, a body grown above another's error, an ownership error and a type error typed, a `T?` in a body, a blank line, comment and doc comment between functions (all kept), a signature changed and a declaration added (none kept)): every diagnostic and every body's tree against an analysis with nothing kept; `kept_layers_are_what_checking_afresh_makes` (root, dependency, C++ header); `a_layer_being_edited_is_not_kept` | `dz_driver/tests/editor_caches.rs` |
