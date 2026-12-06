---
id: T-0428
title: An editor keystroke instantiates the program's own generics again
milestone: M9
status: done
kind: deferral
area: editor
where: `dz_mono/src/lib.rs`, `Memo`, `Worklist::walk`, `monomorphize_with`; `dz_driver/src/lib.rs`, `instantiation_kept`
---

What T-0023 left (2026-12-06). With the editor's other phases kept between analyses,
instantiation is the largest part of a keystroke on the roguelike: ~28M of ~76M
instructions (release, callgrind, an edit inside `main`'s body; `crates/dz_driver/examples/
keystroke.rs`). On hello it is ~2M of ~17M, so it grows with the program, which is what
T-0023 was about.

**Why it is redone.** The editor instantiates only for its two diagnostics (`DZ0536`,
`DZ0590`, `dz_mono::diagnose_only`). Since T-0023's stage 4 a walk of a `std` template is
recorded and asked again next time (`Memo`), since `std` never changes and the table does
not while the interface does not. The program's own bodies are not: every keystroke visits
every non-generic body of the program to find what it asks for (~11M on the roguelike,
`visit_body` from the roots), and walks each of the program's templates at each argument
list (~13M with the replays).

**The fix.** Record the program's walks too, keyed as type checking keys a kept body
(`dz_check::reuse::key`: the file, the owner, and the hash of the function's text), under
the same interface (`Memo::begin`). Two things differ from `std`'s:

- A program body moves when text above it changes, and an `Asked` holds the place of the
  call that asked (`at`, read only if the request ends in a diagnostic). Store `at` counted
  from the body's start and move it on replay, as `reuse::Session::reuse` moves a kept
  body's spans; a walk with an `at` outside its own body is not recorded (a macro's code
  points at the invocation).
- A root (a non-generic body) is visited with no arguments; record its requests the same
  way, under its key and an empty argument list.

A walk that said something is walked again, as now.

**Test.** `crates/dz_driver/tests/editor_caches.rs`: after each edit in
`kept_bodies_are_what_checking_afresh_makes` and `kept_layers_are_what_checking_afresh_makes`,
the kept analysis's diagnostics equal a fresh one's (they already compare); add an edit that
makes a program generic recurse without end (`DZ0536`) above another body, so a recorded
`at` has to move, and assert `editor_instantiation_reuse` replays the program's walks on an
unchanged keystroke.

Done when a keystroke inside one body of the roguelike walks only that body and what its
requests reach anew, and its instantiation is a few million instructions.

**Done (2026-12-06).** The program's walks are kept under `ProgramKey` (the file's name,
the owner, the hash of the text from the name to the body's end, `extent`), with each `at`
counted from that start; a root is kept under an empty argument list. A module whose roots
ask exactly what they asked last time, under the same called methods and program templates
(`Memo::context`), and which said nothing, is not walked at all. A roguelike keystroke's
instantiation went from ~35M to ~7.8M instructions (3.6 → 1.3 ms, release).

## Where the code is

| What | Where |
|---|---|
| The editor's instantiation, diagnostics only, and its memo | `crates/dz_mono/src/lib.rs`, `diagnose_only`, `Memo`, `Asked`, `Worklist::walk` and `ask` |
| A program walk's key and the text it covers | `crates/dz_mono/src/lib.rs`, `ProgramKey`, `program_key`, `extent` |
| Keeping and replaying a program walk, its places moved | `crates/dz_mono/src/lib.rs`, `Worklist::walk_program`, `replay_program`, `recorded` |
| A module left as it was: its seeds and context | `crates/dz_mono/src/lib.rs`, `monomorphize_with`, `Worklist::seed`, `Memo::seeds`, `Memo::context` |
| The test | `crates/dz_driver/tests/editor_caches.rs`, `kept_instantiation_is_what_afresh_makes` |
| The memo kept per project and keyed on the interface | `crates/dz_driver/src/lib.rs`, `instantiation_kept`; `crates/dz_check/src/reuse.rs`, `BodyReuse::interface` |
| A body's key, and moving spans with it | `crates/dz_check/src/reuse.rs`, `key`, `Session::reuse`, `shift` |
| Measuring a keystroke | `crates/dz_driver/examples/keystroke.rs` |
