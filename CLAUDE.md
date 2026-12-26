# Dazzle — working notes for Claude Code

`docs/agents/write-a-program.md` is for those *using* Dazzle to write a program; it is not
for work on the compiler.

Dazzle is a light, safe systems language for games and engines, embedded systems, tools and
real-time code. It is C++-grade in control, but with RAII reduced to three special members,
enforced encapsulation, and definition-site generics. The compiler is written in Rust.
**Its backends are C and Cranelift** (D-0145, decided 2026-12-02): 0.3 compiled to C++17;
0.4 emits C (`crates/dz_c`), built by any C compiler (clang, GCC, MSVC, TCC: TCC is a
compiler choice, not a backend), and its foreign interface is the C ABI. The C++ backend,
`dz_cpp`, is gone (T-0342). C++ headers are still imported, and the C reaches them through
`extern "C"` wrappers `dz` generates (D-0146, T-0352: `crates/dz_c/src/wrap.rs`,
`crates/dz/src/wrap.rs`); a C++ compiler builds only those and a library's C++ sources.
The Cranelift backend is planned beside C, for faster builds and a JIT (T-0343), so keep the
lowering `dz_c` works from as data, not C text.

**Always `git pull` first**, before reading or changing anything else in a session. The
work happens from more than one machine and in cloud sessions, so a checkout that has not
pulled is reading stale tasks and may redo or contradict work already merged. A SessionStart
hook (`.claude/settings.json`) runs `git pull --ff-only` and prints the result; if it says
the pull failed, or the pull cannot fast-forward cleanly (uncommitted changes, a conflict, a
diverged branch), stop and tell the user rather than stashing, rebasing or resolving it.

Where it stands: 0.5 is released (2026-12-17, at r296; 0.4.1 was 2026-12-12 at r258, 0.4
2026-12-07 at r230, 0.3 2026-12-02 at r186, 0.2 2026-11-17, 0.1 2026-11-04). M0–M8, M10,
M11, M14 and M15 are done, and M21's tasks; most of M9 (`dz lsp` and the VS Code extension)
was pulled forward; what 0.3, 0.4 and 0.5 were is in the `## Now` section of
`docs/tasks/README.md`. **The next release is 0.6**, whose plan the user has not set yet: it
starts with what 0.5 moved to it (the user's call, 2026-12-17), in `docs/roadmap.md`: the
profiler in the language, `#for` over a type's fields and two speed tasks (`As<T>` and static
and shared libraries are done). On `master` the code's version is `0.6.0-dev` until the user asks for the
release. **`docs/tasks.md` is the backlog** — what is next, and every open task by
milestone. Spec §19 is the roadmap.

**The website lives in `dazzle-lang/dazzle-lang.github.io`** and is two versions of the
docs (2026-11-30, the user's call): the latest release's at the root, built from that
release's tag and frozen, and the language as it is being built under `/next/`, built from
this repository's `master` on each push there and once a day. A session that changes the
language edits the site's `master` branch only; its `CLAUDE.md` says how the two differ and
what happens at a release. The specification and the roadmap page (`docs/roadmap.md`) are
generated, so they are never copied by hand. **The milestones are not on the site**
(2026-12-09, the user's call): M1 to M22, spec §19, were out of date and unclear about what
is done, so §19 is left out of the spec's pages. **The next release's plan is**, on
`/next/` alone, which always shows it: `docs/roadmap.md`, which names no milestone. The decisions are not on the site (2026-11-30, the user's call): each is the record of a
question as it was settled, some changed since, and a reader of the site wants the language
as it is, which is the spec. A `D-NNNN` the spec cites links to its file here.
Its tour, start pages, comparisons, status and benchmarks are written by hand, and **kept in
step with the language by the session that changes it**: one that finishes or changes a
feature searches the site's `src/content/docs/` for it (its checkout is beside this one,
`../dazzle-lang.github.io`), fixes what is now wrong, runs `npm run build && npm run check`
there, and commits and pushes it with the compiler change, by its own `CLAUDE.md`'s rules.
The user should never have to ask for it, nor read a list of pages left out of date.

**Formatting is rustfmt's**, configured by `rustfmt.toml` (`use_small_heuristics = "Max"`,
which is what keeps it close to how this repository was written by hand). Run `cargo fmt
--all` before finishing; CI checks it on a **pinned** toolchain, as it does clippy, so a new
Rust release cannot turn the build red on its own.

## The documents

Each is a folder of small files, so read the one you need rather than all of it.

- **`docs/spec/`** — the language contract, one file per top-level section; `README.md` is
  the index and holds the revision number. See below.
- **`docs/decisions/`** — spec §18: every design question the user has settled or left open,
  one `D-NNNN` file each. `D-00NN` is what older text cites as `18.NN`.
- **`docs/tasks.md`** — **the backlog: read it first.** What is next, then every open task,
  one line each, grouped by milestone. **When asked what there is to work on, answer from
  it**: any open bug filed more than three days ago first, which a SessionStart hook
  (`tools/hooks/old_bugs.py`) lists, then the next release's plan, in its order, then the other
  milestones (the user's rule, 2026-12-14: seven bugs found while doing other work sat four
  to nine days, and 0.4.1 was released over them, because five were in no plan). A defect is
  `kind: bug` even when its fix is speed or a refusal lifted: a regression, or valid code
  refused, is a bug, never a feature. It is generated from
  `docs/tasks/`, so it is always current: **never edit it by hand.**
- **`docs/tasks/`** — open and done work, one `T-NNNN` file each with a `milestone`, `status`,
  `kind` and `area` header; deferrals are `kind: deferral`. Add a task with `python
  tools/track.py new task "…" --milestone M12 --area …`; close one by setting `status: done`.
  A PostToolUse hook then rewrites `docs/tasks.md` (or run `python tools/track.py index`).
  `docs/tasks/README.md` has the rules. **Before searching the code for a task, read its
  file's "Where the code is" table**; if it has none, or it is wrong, write or fix it as
  part of the work, so the next session does not search again.
- **`docs/log/`** — the build log, one file per milestone (`README.md` is the index): what
  was built and decided, and why. Add what you built to the matching file when you finish;
  read one only when you need the history behind something.
- **`docs/testing.md`** — the test map: which corpus covers what.
- **`docs/soundness-ties.md`** — why ties are sound: what each rule of §6.7 is for and what is
  trusted. A change to a ties rule is checked against it.
- **`docs/memory.md`** — where a program's memory comes from at run time: the region stack,
  what it keeps, slots, holes, threads, the heap fallback, per system, and the test that
  holds each rule. A change to `std/memory`'s regions or the pages natives keeps it true.
- **`docs/roadmap.md`** — the next release's plan, with no milestones; the roadmap page on
  the website's `/next/` and its "not built yet" tables (the threads page's) are made from it. A row names the tasks that build it, so closing
  them marks it done: add a row when the plan grows, and split a task that covers more than
  its row before closing it.

Run `python tools/track.py check` after editing any of them: it checks every task's and
decision's header, that ids are unique and exist where cited, that every `§N.M` in the
spec names a real heading, and that `docs/tasks.md` matches the task files.

## The spec is the contract

**`docs/spec/` is the source of truth for the language.** Read the relevant section before
implementing anything, and cite section numbers in code comments and commit messages
(`spec §6.4`). Section numbers are stable — do not renumber them; if you must insert a
section, append rather than shift.

- **§0.1** (`docs/spec/00-how-to-read-this.md`) is a one-page summary of the whole language.
  Start there.
- **§18** is `docs/decisions/`. **Do not silently re-decide anything there.** If
  implementation reveals a decision was wrong, say so explicitly and ask.
- **§19** is the roadmap (M0…M16); its rows are the milestones tasks belong to.
- **§21** is the language changelog. See below.

The user drives language design; Claude writes the compiler. Propose alternatives freely,
but design changes are the user's call, not something to slip into an implementation.

### The version is 0.5

**0.5 was released on 2026-12-17** (`v0.5.0`, at revision 296), 0.4.1 on 2026-12-12
(`v0.4.1`, at revision 258), 0.4 on 2026-12-07 (`v0.4.0`, at revision 230), 0.3 on
2026-12-02 (`v0.3.0`, at revision 186), 0.2 on 2026-11-17 (`v0.2.0`, at revision 143) and
0.1 on 2026-11-04 (`v0.1.0`, at revision 117), each the user's decision. A compiler release
is a tag, `v0.5.N`, built and published by `.github/workflows/release.yml`, with
`docs/releases/<tag>.md`, when there is one, as its notes; tag one only when the user asks
for a release.

**Between releases `Cargo.toml` says the next one with `-dev`** (T-1364, the user's call,
2026-12-26), so a `dz` built from `master` says `0.6.0-dev+2511047 (2026-12-26)`, and never that
it is the release before. A release's commit takes the `-dev` off, which the workflow checks
against the tag, and the commit after it sets the next, `0.7.0-dev`.

**Do not bump the version number** otherwise: the next version is the user's call. The spec
is *revised*, not versioned: `r1`, `r2`, … in §21. If a change feels big enough to deserve a
version bump, it deserves a revision row and nothing more.

### Every language change gets a changelog row

**Any change to the language goes in §21 as a new revision row**, in the same edit that
changes the language. That means syntax, semantics, keywords, operators, precedence, a new
or reversed decision, or anything that changes what a valid Dazzle program looks like.

- One row per revision, newest first: `| rN | date | what changed and why |`.
- Write what a *user of the language* needs to know, not what the compiler now does.
  "`or` is non-associative" — not "added `CHAINED_OR` to `codes.rs`".
- A revision may cover several related edits; do not split one design change across rows.
- Bump the revision number in `docs/spec/README.md` at the same time.

**Compiler work is not a language change** and does not belong in §21 — new crates, new
diagnostics for existing rules, refactors, performance, test infrastructure. Those go in
`docs/log/`. The test: if a Dazzle program's meaning or spelling changes, it is §21; if
only the compiler's internals change, it is `docs/log/`.

## Repository layout

```
docs/spec/            the language specification, one file per section (the contract)
docs/roadmap.md       the next release's plan; the website's /next/ roadmap page comes from it
docs/decisions/       D-NNNN: design decisions, spec §18
docs/tasks.md         the backlog: open tasks by milestone, generated — read it first
docs/tasks/           T-NNNN: open and done work, one file each
docs/log/             build log, one file per milestone
docs/testing.md       test map: what every corpus below covers
tools/track.py        lists, creates and checks tasks and decisions; writes docs/tasks.md
tools/hooks/          Claude Code hooks, wired up in .claude/settings.json
crates/
  dz_span/            Span, SourceMap, line/column mapping
  dz_diag/            Diagnostic model + rendering (codespan-reporting)
  dz_lex/             the lexer (spec §2)
  dz_ast/             the syntax tree, plus a span-free `dump` used by tests and `dz parse`
  dz_hir/             the resolved, typed tree + `Ty`, built by the checker (spec §17.1)
  dz_parse/           recursive-descent + Pratt parser (spec §20)
  dz_fmt/             the formatter
  dz_project/         dazzle.toml, source globs, the dependency graph (spec §3.1, §3.2), and
                      the standard library, `src/std/**/*.dz` — real Dazzle, module `std`,
                      one declaration to a file, listed in `STD_SOURCES` (spec §14.4)
  dz_macro/           macro declarations checked, invocations matched and expanded with
                      hygiene, between parsing and resolution (spec §12); a token the macro
                      wrote has the invocation's `#name` as its span, a captured one its own
  dz_resolve/         module symbol tables, name resolution, visibility (spec §3, §4)
  dz_check/           the type checker (spec §5, §7, §9, §10, §11); a body's checks are in
                      `src/check/`, one file per topic, listed at the top of `check.rs`
  dz_flow/            ownership, moves, drops, definite return (spec §6)
  dz_mono/            monomorphization: which instances each module needs (spec §8.4)
  dz_c/               C11 emission, the runtime, and the C side of the C++ wrappers (spec §16,
                      §15.6)
  dz_clif/            the Cranelift backend being built beside it (T-0343), `--backend cranelift`
                      in a `dz` with the feature `cranelift`: it reads `dz_c`'s pieces
  dz_cppimport/       `import cpp`: libclang (loaded at run time) reads a header into plain
                      declarations, which become a module of their own (spec §15)
  dz_driver/          the analysis pipeline as a library, shared by the CLI and the LSP;
                      `analyse_with` lets unsaved editor buffers stand in for files
  dz_lsp/             the language server (spec §17.4): `lib.rs` is the protocol loop,
                      `ide.rs` the queries (hover, definition, completion, outline), which
                      take an `Analysis` and an offset and are tested without a client
  dz/                 the `dz` CLI
editors/vscode/       the VS Code extension (it has its own CLAUDE.md)
tests/lex|parse|fmt/  lexer, parser and formatter snapshot corpora
tests/errors/*.dz     one program per mistake, whole pipeline, exact // expect: codes —
                      where rules in combination are tested
crates/dz_driver/tests/feature_matrix/
                      every construct and mistake in every context; add a row to extend it
tests/expand/*.dz     macro expansions as `dz expand` prints them
tests/flow/*.dz       one file per ownership rule, naming its code in `// expect:`
tests/run/            whole programs compiled and executed against an expected.txt
tests/workspace/      multi-module workspaces; typed/ must check with ZERO diagnostics,
                      typeerrors/ has one deliberate failure per type rule
examples/             real projects, every one built by `every_example_builds`, held to `dz fmt`
                      their C libraries (raylib, SDL, RGFW, sokol, stb, miniaudio, Box2D,
                      ImGui) are not in the repository: each recipe names a git URL and
                      `dz build` fetches it, at the commit the example's `dazzle.lock`
                      pins (T-0077); there are no submodules
```

Follow that layout, spec §17.1's, rather than inventing one.

**A big file is a root and a folder of topics** (T-1083): `lower.rs` and `lower/`, `ties/body.rs` and
`ties/body/`, `placement.rs`, `ide.rs`, `clang.rs`, `dz/tests/run.rs`, `dz_flow/tests/placement.rs`; the
run-time's C is `dz_c/src/runtime/*.c`. Each file says in its first line what it holds: read those to find
the one you need (`head -1 crates/dz_c/src/lower/*.rs`), put new code in the file of its topic, and start
a new file when none fits, rather than growing a root.

## Commands

```bash
cargo build --workspace
cargo test -p <crate>            # test the crate you touched; the full suite is slow
cargo test --workspace --no-fail-fast   # before a push that touches std or the pipeline: see Conventions
cargo clippy --workspace --all-targets
cargo insta review               # review snapshot changes interactively
cargo run -p dz -- lex <file.dz>     # tokens
cargo run -p dz -- parse <file.dz>   # syntax tree
cargo run -p dz -- expand <file.dz>  # the file with every macro invocation expanded
cargo run -p dz -- fmt --stdout <file.dz>
cargo run -p dz -- check <dir>   # analyse only; --format=json for every diagnostic as JSON
cargo run -p dz -- fix <dir>     # apply the fixes the compiler is certain of (--dry-run)
cargo run -p dz -- explain DZ0401    # a diagnostic's rule, why, and a wrong and right program
cargo run -p dz -- c     <dir>   # generate C into <dir>/build/c
cargo run -p dz -- run   <dir>   # build and execute; DZ_CC picks the C compiler
cargo run -p dz -- lsp           # the language server on stdio (what VS Code runs)
python tools/track.py tasks --milestone M12   # open tasks; see docs/tasks/README.md
python tools/track.py check      # after editing anything under docs/
```

## Invariants that must not be broken

These are load-bearing. Breaking one is a real regression even if tests still pass.

1. **The lexer and parser never bail.** Every error produces a diagnostic *and* a token or
   AST node, so the stream is always complete. The LSP runs this code on half-typed source
   on every keystroke (spec §17.2).
2. **Spans are byte offsets into the file exactly as it is on disk.** Never normalise line
   endings by rewriting the buffer — handle `\r\n` and lone `\r` during the scan. A UTF-8
   BOM stays in the text and is skipped as whitespace, so offsets never shift.
3. **Every phase is a pure function of its input**, so results can be cached per module and
   the LSP can re-run only what changed.
4. **Diagnostic codes are stable and never reused.** Ranges are documented in
   `crates/dz_diag/src/codes.rs`. Tests assert on codes, not on message text, so wording
   stays free to improve.
5. **Error messages point at user code, never at generated code.** This is spec principle 4
   and the reason for definition-site generics and Dazzle-side monomorphization.
6. **One diagnostic per token position.** The parser suppresses cascades, so a single
   mistake produces a single error rather than four restatements of it.
7. **Generated C must compile warning-clean on more than one compiler.** `-std=c11
   -fno-strict-aliasing -fno-finite-loops -Wall -Wextra`, and check both clang and gcc (and
   `cl.exe /W4`); CI holds every row to it, `-Werror` and msvc's `/WX` (T-0607): the C++ shim once used
   `__is_pointer`, which exists only in Clang. A C error in generated code is a compiler
   bug, never a user error.
8. **`typed/` and `typeerrors/` are a matched pair.** A checker that rejects valid code is
   as broken as one that accepts invalid code. When you add a rule, add a case to BOTH.
9. **`::` is resolved at compile time, `.` is not.** Name resolution handles `::` paths;
   `.field` and `.method()` need the receiver's type and belong to the type checker. Do not
   blur that line — it is what keeps M2 and M3 separable (spec §3.3).
10. **The formatter only ever changes layout.** Its tests assert idempotence, tree
   preservation, and that output re-parses; it refuses to touch a file with syntax errors
   rather than silently dropping the broken parts.

## Conventions

- **Diagnostics** carry a code, a primary label with a span, and usually a `help:`. Look at
  `crates/dz_lex/src/lexer.rs` for the house style — the message says what is wrong, the
  label says what is wrong *at that span*, and the help says what to do about it.
- **Tests**: snapshot corpora for breadth (`tests/lex/*.dz`), plus targeted unit tests that
  pin one spec rule each so a regression names the rule it broke instead of producing a
  large snapshot diff. Every rule in the spec should end up with a test. The spec carries
  no status markers (`[DECIDED]`, `[PROPOSED]`, `[OPEN]`, removed 2026-12-12, the user's
  call): a rule cites its decision as `(D-NNNN)`, and an unsettled one is a decision with
  `status: open` or a task, never a note in the spec's text.
- **A test must not depend on the host.** CI runs on Linux, macOS and Windows, and it has
  caught this three separate times — each one a test that passed only on the machine it was
  written on:
  - an **OS error message** in a snapshot ("The system cannot find the path specified. (os
    error 3)" against "No such file or directory"). Keep it in the *diagnostic*, where
    "permission denied" versus "not found" matters to a user; redact it in the test.
  - **line endings**: git checks non-`eol=lf` files out as CRLF on Windows, so a fixture
    compared byte-for-byte needs a `.gitattributes` entry *and* a test that normalises.
  - **an environment variable the test does not control**: `DZ_CC` and `DZ_CXX` are set by
    CI, and a test asserting compiler precedence passed vacuously until it cleared it.

  The rule that catches all three: a snapshot pins *Dazzle's* behaviour. Anything in it
  that comes from the operating system, the checkout, or the environment is noise and
  belongs behind a redaction.
- **Comments** explain *why*, especially where a choice looks arbitrary. Do not narrate
  what the code already says.
- **Commit each task as soon as it is done, one commit per task; push only when the user
  asks** (the user's rules, 2026-12-06). A commit carries one task's code, tests, task-file
  status, `docs/log/` entry and spec rows, so it stands on its own, and a session stopped
  part-way still leaves its finished tasks landed. Commit once that task's tests pass,
  without asking: never hold finished tasks to commit together at the end. Tasks share
  files (the changelog, the spec, the log, the tasks README), and on 2026-12-06 four held
  back took a worktree and a script to split again. A brief that hands a subagent or a
  session several tasks says this too. A branch of several tasks lands as several commits.
- **A design under discussion is not a finished task** (the user's rule, 2026-12-06). While
  the user and Claude are still settling a design or a batch of decisions, write what is
  agreed into the task and decision files but leave it uncommitted; commit once the user
  says it is settled. On 2026-12-06 six commits landed mid-discussion, one of them a rule
  misunderstood and corrected two minutes later.
- **One commit per task means one, not one per step** (the user's rule, 2026-12-07). A
  task's code, the finding it led to and its task file are one commit, not three. The
  decisions settled in one conversation go in one commit when it ends, folded into their
  task's commit where that is still to be made, never one commit per answer. A brief to a
  subagent or a session says "one commit per task, not per step". T-0347 got five commits
  on 2026-12-06: an agent split its one task into three, and two of the user's answers
  from one conversation were committed one by one.
- **Before a push, run the tests the change can reach** (the user's rule, 2026-12-02), with
  `--no-fail-fast`: `cargo test` stops at the first failing test binary, so one failure
  hides the rest.
  - **Docs, `*.md`, `tools/`, `editors/` only:** no Rust tests (CI skips these paths too);
    `python3 tools/track.py check` for `docs/`, and the extension's own checks for `editors/`.
  - **`std`, or a crate the pipeline runs through** (`dz_span`, `dz_diag`, `dz_lex`,
    `dz_ast`, `dz_parse`, `dz_macro`, `dz_project`, `dz_resolve`, `dz_hir`, `dz_check`,
    `dz_flow`, `dz_mono`, `dz_driver`): the whole suite, `cargo test --workspace
    --no-fail-fast`. `std` is read by every crate's tests, so a change to it changes
    snapshots far from the edit: `dz_check`'s `hir_typed` prints every `std` body. From
    T-0175 to T-0177 three commits each ran their own crate's tests and left `master` red on
    every platform, and the next session pushed on top of it.
  - **A crate nothing else builds on** (`dz_c`, `dz_cppimport`, `dz_fmt`,
    `dz_lsp`, `dz`): its own tests and those of the crates that use it, which for a backend
    or the importer is `dz` too (`cargo test -p dz_c -p dz --no-fail-fast`).
  - **Only test files or fixtures** (`tests/`, a crate's `tests/`): the test binaries that
    read them.
  - When unsure what a change reaches, the whole suite. Accept a changed snapshot only after
    reading its diff, and never one that pins something the test is not about.
- **A change to where memory goes is measured before it is committed** (the user's rule,
  2026-12-10). That is `std/memory`, the pages natives in `dz_c`'s runtime, or placement in
  `dz_flow`. Work on the program that motivated the change, with a unit test or `dz
  placements --heap` on it, which take seconds; benchmark only at the end. Then run `python3
  tools/bench_ab.py`, which compares the last commit with the working tree over the bench
  suite: it generates every program's C with both compilers and times only those whose C
  differs (the same C is the same program; `--all` times them anyway), for time, peak MiB
  and page faults. Add `--instructions` on Linux only when the machine is busy (`uptime`):
  it runs each program again under callgrind, about twice the time (the user's call,
  2026-12-15, after two full runs timed sixteen programs a change could not reach). Put its
  table in the task file, and explain or fix every row it marks worse; never leave one.
  Each such change used to be measured on the program that motivated it alone, and what it
  cost the others turned up days later: T-0522 cost `json` 2% (T-0547) and every slotted
  array 2 MiB on Linux (T-0551).
  Windows is the main target: a change made elsewhere that touches the region allocator
  says in its task that it has not been measured there. A change to what goes on the heap
  or in a shared region also changes `dz_flow`'s
  `what_the_corpus_sends_out_of_a_region_is_pinned` snapshot (T-0552). Read every line of
  its diff before accepting it: a line that moved to the heap is a regression unless the
  task says why. CI then holds every bench program's peak memory and page faults on each
  system and compiler, `tests/bench_programs/pins/` (T-0565): run `python3
  tools/bench_pins.py` before pushing such a change. A row that moves, better or worse, fails
  it, and the pin file it prints is committed with the change only once the task explains
  each moved row. Pins are made by a run on their own system: a Linux or macOS row moved
  by a change made on Windows is re-pinned from that CI run's log, never guessed.
- **What a change to memory may trade** (the user's rule, 2026-12-11). Judged per bench
  program, on every system and compiler it was measured on:
  - **Between programs: no program may get worse**, whatever the others gain. Worse is past
    the noise: 3% in time on Windows (`bench_ab`, same build both sides, moved up to 3.1%),
    1% in instructions on Linux, or past the pins' tolerance in peak and faults. A change
    that makes one worse is fixed, or that one loss goes to the user as an exception, said
    so in the task; it is never landed on the strength of the others' gains.
  - **Within a program: speed first, capped.** A program may spend up to 2% more peak for
    each 1% it gets faster, and never more than 10% or 4 MiB in all. T-0550 (6% faster,
    +9% peak) and `SHARED_GROW_SPARE` 2 to 4 (9% faster, +8%) pass; 4 to 64 (2% faster,
    +12%) does not. More peak bought by nothing is worse, as above.
  - Page faults are no currency of their own: what they cost shows in time and in peak.
- **After a push, check CI** (`gh run list --branch master`) and fix a red `master` before
  starting anything else. A push cancels the run before it, so a failure can sit behind
  cancelled runs; the SessionStart hook (`tools/hooks/ci_status.py`) prints `master`'s latest
  finished run, so a session starts knowing.
- **Clean up after landing.** Once a branch's work is on `origin/master`, switch back to
  `master`, pull, and delete the branch (local and remote) and its worktree, in the same
  session. Before deleting one, check `git log origin/master..<branch>`: work may have landed
  rebased, so compare what it holds, not commit ids. A branch left with unpushed commits is
  said in the wrap-up, never left silently: on 2026-11-14 `bugs-0.2` held eight finished
  fixes that `master` still listed as open.
- **No AI attribution in commits or PRs**: no `Co-Authored-By: Claude` trailer, no
  "Generated with Claude Code" line. The README's "How Dazzle is made" section discloses it
  once for the whole repository; `.claude/settings.json` turns the trailers off.
- **PRs merge by rebase** (the repository allows nothing else), so history stays linear: a
  PR of one task is one commit with a full message, which lands on master as it is.

## Environment gotchas

- **Never use a heredoc** (`<<'EOF'`, `<<PY`, …) in a Bash command. Here they silently turn
  `\\` into `\`, which once made the lexer's escape tests look wrong and then corrupted the
  Python script written to fix them. A PreToolUse hook (`tools/hooks/no_heredoc.py`) refuses
  them. Use `Edit` to change a file, `Write` for a new one, and for a script: `Write` it to
  the scratchpad and run it in a separate Bash call — never pipe it in.
- **Linux has no `python`**, only `python3`: use `python3 tools/track.py …` there. The
  hooks pick whichever exists; until 2026-11-14 they called `python`, so on Linux none of
  them ran, the heredoc guard included.
- Windows. The Bash tool is Git Bash (POSIX sh); PowerShell is also available. Prefer
  forward slashes in paths.
- `.gitignore` uses CRLF and had no trailing newline — appending with `>>` once produced
  `*.pdb/target`. Check the last byte before appending to any file.
- The `dz` binary is at `target/debug/dz.exe`.

## History

The compiler was prototyped in Odin and ported to Rust once the port passed the same corpus
with better diagnostics (spec §17 says why Rust); git history has the Odin sources.
