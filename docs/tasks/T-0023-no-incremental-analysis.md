---
id: T-0023
title: No incremental analysis
milestone: M9
status: done
kind: deferral
area: editor
where: `dz_driver/src/lib.rs`, `parsed_kept`, `resolve`, `check` and `ownership_kept`; `dz_resolve/src/lib.rs`, `resolve_from`; `dz_check/src/reuse.rs`; `dz_check/src/lib.rs`, `check_layered`; `dz_project/src/lib.rs`, `order_in_layers`; `dz_flow/src/cache.rs`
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

**Stage 6, done (2026-12-06): parsing and resolution kept, and nothing copied that did not
change.** Measured first, with a harness that times a keystroke as the language server makes
one (`crates/dz_driver/examples/keystroke.rs`: analyse, then edit inside `main`'s body N
times) and callgrind's instruction counts, since the machine is shared. On hello, a
keystroke re-parsed, deep-copied and rewrote every one of `std`'s trees, and walked every
one of `std`'s bodies to resolve their names (a third of the analysis); on the roguelike,
instantiation was half the keystroke, most of it asking which `impl` an operator reaches.

- **A file's parse is kept** while its text is unchanged (`parsed_kept`, `PARSES`, the
  editor only; a file with a syntax error is parsed again, so its diagnostics stay where
  they are). It builds on T-0025's commit just before: trees are `Arc`s
  (`ParsedFile::ast`), and a pass copies one only if it has something to change in it, so
  a kept tree is shared with the last analysis rather than copied.
- **Resolution is kept per layer**, under the same keys as the checked layers
  (`resolve`, `WALKS`; `dz_resolve::resolve_from`, `WalkedLayer`): which dependencies were
  used and each file's imports. A layer is kept only if walking it said nothing, and every
  `Type::name` it left to the checker because some trait declares `name` is declared by a
  trait below the layer's end. Without that, adding such a trait to the root changes what
  a dependency's walk says; the same question asked by the checker is a bug of its own,
  T-0429.
- **The interface's hash is kept per file** (`hash_tokens`, `TOKENS_HASHED`): only the
  edited file is lexed again. `std`'s files are not hashed at all; their names stand for
  their text.
- **A kept layer's bodies are shared**: `Hir` holds each `Rc<Body>`, so copying a layer
  out no longer copies every body in it.
- With T-0025: `std`'s trees shared rather than copied and rewritten, `std`'s texts
  indexed once per process, and which `impl` a call reaches asked of that trait's
  implementations alone (`TypeTable::impls_of`), which was most of instantiation's cost.

A keystroke inside `main`'s body, same day, the compiler before both commits and after them
interleaved (median of 30, wall; callgrind, instructions):

| Project | Release | Debug | Instructions |
|---|---|---|---|
| `tests/run/hello` | 11.4 → 3.8 ms | ~29 → ~10 ms | 77M → 20M |
| `examples/roguelike` | ~31 → 13.5 ms | ~112 → ~46 ms | 232M → 85M |
| `examples/sdl3` | ~17 → 8.4 ms | ~55 → ~32 ms | 133M → 67M |

The roguelike's first analysis went from 1 963M to 1 572M instructions. Every editor
analysis starting from kept parses, walks and layers says exactly what one with nothing kept
says (`kept_layers_are_what_checking_afresh_makes`, which now also asserts that parses and
walks were reused; `a_walk_a_later_module_decides_is_walked_again`, which adds and removes a
root trait a dependency's path depends on, both ways round, and asserts the kept analysis's
diagnostics equal a fresh one's).

**Closed (2026-12-06).** The language server no longer analyses the whole project again: a
keystroke re-parses the edited file, re-walks and re-checks the edited layer's interface and
the edited body, and reuses the rest. What a roguelike keystroke still spends (85M
instructions, release): instantiation ~28M, the program's own bodies and templates walked
again (T-0428, the largest); type checking ~12M, of which copying the kept layer's table and
symbols out ~11M (avoiding it needs a table the check can add to without changing the kept
one: persistent structures, or a check rolled back to a layer's end, a design of its own);
resolution ~11M, most of it making symbols for raylib's header again (`collect_foreign`:
symbols are collected whole, only the walk is kept); dropping the last
analysis ~9M; ownership ~7M. Elsewhere:

- **A build** keeps none of this, being a new process each time: T-0430. Its C output is
  T-0424.
- **Placement** is still whole-program when hover asks: T-0291.
- **`std` in a one-shot process**, every `dz check` an agent runs: T-0025.
- **Whether some trait declares a name** is asked of later layers too: T-0429.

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
| A file's parse kept while its text is: `parsed_kept`, `PARSES`; `std`'s trees shared, `std_trees` | `dz_driver/src/lib.rs` |
| Trees shared as `Arc`s and copied only by a pass with something to change: `ParsedFile::ast`; `SourceFileAst::has_cfg_if`, `has_macro_calls`, set by the parser; `strip`, `expand`, `join_module` (`Arc::make_mut`) | `dz_resolve/src/lib.rs`, `dz_ast/src/lib.rs`, `dz_parse/src/{lib,item,cfg,macros}.rs`, `dz_driver/src/cfg.rs`, `dz_macro/src/lib.rs`, `dz_resolve/src/methods.rs` |
| Resolution kept per layer: `resolve`, `WALKS`, `LayerKey`; `resolve_from`, `WalkedLayer`, `silent`; the names left to the checker, `Walker::trait_fns` | `dz_driver/src/lib.rs`, `dz_resolve/src/lib.rs`, `dz_resolve/src/walk.rs` |
| The interface's hash kept per file: `hash_tokens`, `TOKENS_HASHED` | `dz_check/src/reuse.rs` |
| A kept layer's bodies shared: `Hir::bodies` as `Rc<Body>` | `dz_hir/src/lib.rs` |
| An `impl` asked of one trait's implementations: `impls_of`, `impl_of`, `resolve_impl` | `dz_check/src/impls.rs` |
| Measuring a keystroke: `keystroke`; `parse_and_walk_reuses` for tests | `dz_driver/examples/keystroke.rs`, `dz_driver/src/lib.rs` |
| Tests: `kept_bodies_are_what_checking_afresh_makes` (nothing changed, a body grown above another's error, an ownership error and a type error typed, a `T?` in a body, a blank line, comment and doc comment between functions (all kept), a signature changed and a declaration added (none kept)): every diagnostic and every body's tree against an analysis with nothing kept; `kept_layers_are_what_checking_afresh_makes` (root, dependency, C++ header; parses and walks reused); `a_layer_being_edited_is_not_kept`; `a_walk_a_later_module_decides_is_walked_again` | `dz_driver/tests/editor_caches.rs` |
