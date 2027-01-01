# Tasks

One file per task, `T-NNNN-slug.md`. **`docs/tasks.md` is the backlog**: every open task,
one line each, grouped by milestone — read it first. It is generated from these files by
`python tools/track.py index` and never edited by hand; a hook rewrites it whenever a task
file changes, and `check` fails while it is stale. To change the backlog, change a task file
(or the `## Now` section below, which it copies). For other views, the script reads only
each file's header:

```bash
python tools/track.py tasks                      # every open task
python tools/track.py tasks --milestone M12      # one milestone's open tasks
python tools/track.py tasks --area llm-tooling   # one area; --kind deferral|design|…
python tools/track.py tasks --status all         # done and dropped ones too
python tools/track.py milestones                 # open and done counts per milestone
python tools/track.py show T-0050                # one task in full
python tools/track.py new task "Title" --milestone M12 --area stdlib --kind feature
python tools/track.py check                      # headers, ids, milestones, §-references
```

## Now

**What the audits of 2026-12-22 to 2026-12-26 found is fixed**, but for the bugs still open in the
[backlog](../tasks.md), none of them safe code that is accepted and wrong. The audits are
`docs/audit-2026-12-22.md` and `docs/audit-2026-12-23.md`, of the compiler and the library,
`docs/audit-game-2026-12-24.md`, of what a large game found, and four since then, on ownership, C
libraries, valid programs, and references and views, whose findings are tasks T-1136 to T-1360.
`tools/fuzz_mix.py`, `fuzz_std.py`, `fuzz_std_views.py`, `fuzz_layout.py`, `fuzz_ties.py`, `fuzz_views.py`, `fuzz_nest.py`, `fuzz_held.py`, `fuzz_walks.py` and `fuzz_closures.py` write programs
at random and look for more: run them on a change to the checker, the ties or the code generated.

**Next**: T-1148, a loop over a map's values that grows them is refused, then the questions left for the user.

**0.6 is released (2026-12-27, `v0.6.0`, at r511)**, the user's call: what the audits found, the second
reference checker (T-1390 to T-1441), which the user put before the release, and most of what 0.5 had
moved to it. Its notes are `docs/releases/v0.6.0.md`. **0.7 has no plan yet**; the user sets it. What
0.6 moved to it is `docs/roadmap.md`'s parts. After the release the user wants deeper audits, and then
to make a game in Dazzle.

**0.5 is released (2026-12-17, `v0.5.0`, at r296)**, the user's call: the web, the
roguelike, safe code that was wrong and the spec's findings done, every bug open that day
fixed, and the rest of the plan moved to 0.6 ("move those to 0.6 and we will release v0.5
as it is"). Its notes are `docs/releases/v0.5.0.md`.

**An audit of the whole repository (2026-12-22)**, `docs/audit-2026-12-22.md`, found 88 faults,
22 of them safe code that reads the wrong memory or gets wrong values. They are T-0784 to
T-0871, worst first; the tests that would have found them are T-0872 to T-0883, improvements
T-0884 to T-0894, and what the language should do D-0178 to D-0193. The user settled the seven
that critical bugs waited for the same day (D-0179, D-0180, D-0185 to D-0188, D-0190); the other
nine are open.
The audit would fix the first four, T-0784 to T-0787, before any other work, and release them as
a 0.5.1: they are in 0.4.1 and 0.5.0 too. Those four and T-0788 were fixed the same day, and
T-0895, a leak the placement fuzzer found on the way; whether to release them is the user's call.

**What 0.5 moved to 0.6** was `docs/roadmap.md`'s parts until 0.6 was released:
the profiler in the language (T-0442, T-0511 to T-0515), `#for` over a type's fields
(T-0029, done), `As<T>` (T-0088, done), static and shared libraries (T-0083, done), two regions in turn
(T-0398, done) and a small optional's layout (T-0437); with the threads work still parked (T-0443,
T-0444, T-0474), which the roadmap lists since the website's threads page shows its open
rows. The user added what a release does for modules made for an older one (D-0196, T-0937 to
T-0939) on 2026-12-23. Stable vtable ids (T-0587) wait for hot reload. Not in 0.6 unless the user says: the
Cranelift backend (T-0343), hot reload (M13), boards (M17) and the other milestones' open
tasks.

**The 0.5 plan**, set by the user on 2026-12-09: "Adding web support and some other
improvements of open tasks we have, such as also finishing the 10k line roguelike project
that wasn't finished on v0.4". Which open tasks those are was proposed the same day as four
groups, parts 3 to 6 below, and the user took all four. Its parts were `docs/roadmap.md`'s,
row by row, until the release. What follows is the record of how 0.5 was reached.

1. **The web (M18)**, the headline. In this order: targets, `dz build --target web` and how
   `#if` spells what a target has (T-0499, a design for the user), with headers read by
   libclang for the target (T-0020) and the region stack on 32 bits (T-0479, D-0156);
   building through Emscripten (T-0501) and the run corpus under Node in CI (T-0502), the
   first runs on a 32-bit `usize`; the frame loop (T-0500, the user's call: Asyncify, a
   callback `std` drives, or both); **breakout in a browser (T-0504), M18's criterion**;
   files a page carries and saves in IndexedDB (T-0505); then **the roguelike in a browser
   (T-0506)**, once it is finished, as the proof that a large program runs there (the user's
   choice, "Breakout, then the roguelike"). Threads on the web (T-0503): the user prefers to
   keep them, through Web Workers, and settles it when it is built ("not something to worry
   about now").
2. **The roguelike at ten thousand lines (T-0138)**, unfinished in 0.4: features 4 to 6 of
   its "Next, from 2026-12-06" (breeds and items from data in `Rc`, animations in frames that
   allocate nothing, allies), the build measured at about 9,000 lines, and the next "Next" to
   10,000. What it records as hurting comes into 0.5 as tasks of its own. **Done
   2026-12-15**: 11,536 lines using nearly every feature of the language, each where a game
   would (the user's call that day: features, not balance); its findings are T-0686,
   T-0687, T-0689 and T-0690.
3. **Safe code that was wrong**, worth doing early since safety is the language's promise
   (the order between parts is not set): T-0470 (a
   data race in a closure's captures the checker accepts), T-0456 (`std`'s clauses not
   compared with the bodies the ties do not follow; seven omissions found), T-0435 (a drop
   with an effect skipped in a region), T-0495 (a long-lived region keeps every freed small
   value), T-0395 and T-0396.
4. **What the user settled on 2026-12-06 and 0.4 did not build**: part 8 of the 0.4 plan
   below, as it stood. T-0003, T-0027, T-0041, T-0093, T-0094, T-0188, T-0421, T-0423,
   T-0434; the allocators deleted (T-0159); `#load` (T-0441, which also gives the web its
   data with no file system); `#for` over a type's fields (T-0029); `As<T>` (T-0088);
   libraries with an init and a shutdown (T-0083); two regions in turn (T-0398); an edit's C
   files reused (T-0424). Designs written for the user before building: named arguments
   (T-0068) and the profiling API (T-0442).
5. **Speed found since 0.4**: T-0484 (a release link 45 ms slower), T-0437, T-0487, T-0489,
   T-0480.
6. **What agents met**: T-0473, T-0475, T-0455, T-0454, each a small language design for the
   user; T-0518 (`k as i64 < max` compares) is done.
7. **What the spec's rewrite found (r258)**, added by the user on 2026-12-12 and to come
   first, once 0.4.1 is out ("let's tackle those first"): the findings T-0568 to T-0605,
   grouped in `docs/roadmap.md` as wrong C and checker holes (into part 3), what the spec
   allows built as it says, and errors and panics that point at the right place; and what
   keeps the spec and the compiler from drifting apart again, T-0607 to T-0609, with the
   design questions the rewrite raised (T-0598 to T-0604) for the user.

**0.4.1 is released (2026-12-12, `v0.4.1`, at r258)**, the user's call: what the 0.5 plan had
done by then, released for the website's rewritten pages. Its notes are
`docs/releases/v0.4.1.md`.

Not in 0.5: the Cranelift backend (T-0343), hot reload (M13), boards (M17, which will build
on T-0499's targets), the parked threads work (T-0443, T-0444, and T-0474 with them), and the
other milestones' open tasks.

**0.4 is released (2026-12-07, `v0.4.0`, at r230)**, the user's call: C as Dazzle's output
in place of C++, and what the plan below had done by then. The rest of it carried on as it
stood, by the user's call the same day ("we can fix all those other open issues
afterwards"), until the 0.5 plan above took it over on 2026-12-09.
Its notes are `docs/releases/v0.4.0.md`.

**The 0.4 plan**, set by the user on 2026-12-02 when 0.3 was released: what 0.3's plan left
open, moved as it stood, and C as Dazzle's output.

1. **C output (D-0145).** T-0338's prototype, `crates/dz_c`, builds `roguelike_frames` with
   the C++ build's output, and a one-function edit takes 511 ms through clang and 263 ms
   through TCC, against 883 ms through C++ today. **D-0145 is decided (2026-12-02, option 1,
   r187)**: C is the only output and the only foreign interface; C++ header import goes.
   Development builds through TCC, release builds C through clang, Cranelift later beside TCC.
   `dz_c` builds what `dz_cpp` does on Linux and macOS, through clang, GCC and TCC, as fast
   as the C++ output (T-0341, done 2026-12-03), and on Windows through MSVC and clang
   (T-0345, done 2026-12-03). C++ headers are imported through generated C wrappers
   (D-0146, T-0352, done 2026-12-05), and `dz_cpp` is gone: C is the only output (T-0342,
   done 2026-12-05, r189).
2. **Threads, the rest of M19.** Closures (T-0259, done 2026-12-06); a `parallel for` that collects, and jobs
   with dependencies (T-0443, T-0444: parked by the user on 2026-12-06 until a program needs
   them, and T-0011 closed); results handed back by a `parallel` block (T-0267, done
   2026-12-06, D-0153); `Once<T>` and a channel (T-0296, done 2026-12-06, D-0152); the ECS
   proof (T-0295, done 2026-12-06, as an opt-in mode; T-0301, done 2026-12-06, the battle on
   one query over a pack, as fast as query2 since T-0436); per-type atomic counts (T-0278,
   done 2026-12-06, D-0154); and what the ties check refuses that it could follow (T-0284,
   T-0285, T-0286, T-0298; T-0297 settled 2026-12-06 as a spec change, r210).
3. **Working with an agent, the rest of M20.** Diagnostics for habits from Rust and C++
   (T-0059, done 2026-12-06, with what an agent's SDL2 game met: T-0411 to T-0417, T-0419),
   checking a game headless (T-0065, done 2026-12-06, as a pattern in the agent's guide),
   T-0330 (closed 2026-12-06), Rust's closure named (T-0425, done 2026-12-06), and the eval
   (T-0252, done 2026-12-06 as runs by hand that a script judges and records; its first run,
   the paddle request in a fresh session, is the last step of 0.4).
4. **Doc tests (T-0067)**, done 2026-12-06 as a check in the compiler's own suite, not a
   `dz test` feature: every `dz` block in the documents `dz` ships is valid Dazzle. The two
   spec examples the compiler refused were settled by the user the same day (T-0433, r208).
5. **Editor speed (M9):** T-0023 (incremental analysis, done 2026-12-06: a keystroke on the
   roguelike ~31 ms to 13.5 ms release), then T-0428 (the program's own generics instantiated
   on every keystroke), T-0429 (a kept layer can say less than checking afresh), both done
   2026-12-06, and T-0025 (`std` checked once per process, dropped by the user on 2026-12-06:
   about 24 ms a command, which the editor no longer pays).
6. **Placement, the rest of M22:** T-0340 (T-0147's last two cases), T-0291 (placement redone
   for the whole program after any edit), both done 2026-12-06, and T-0336 (the hover says
   which parameters stay in the call).
7. **A large program (T-0138)**: the roguelike toward ten thousand lines, by the user's call
   of 2026-12-02 (it is about 5,000 today).
8. **What the user settled on 2026-12-06**, each decision in its task file, built in this
   order: the small fixes and interop that needed no decision (T-0366, T-0374, T-0375, T-0377,
   T-0378, T-0380, T-0381, T-0371, T-0373, T-0386, T-0390, T-0392, T-0393, T-0394, T-0397)
   and those now decided (T-0003, T-0027, T-0041, T-0051's refusal, T-0093, T-0094, T-0188,
   T-0421, T-0423, T-0434); the allocators deleted (T-0159); `#load` (T-0441); `#for` over a
   type's fields, a trait's default walking them in place of derive, measured on
   serialization (T-0029); `As<T>` (T-0088); libraries with an init and a shutdown (T-0083);
   two regions in turn, measured against the heap before landing (T-0398); an edit's C files
   reused (T-0424). Designs written for the user before building: named arguments (T-0068)
   and the profiling API (T-0442).

**0.3 is released (2026-12-02, `v0.3.0`, at r186)**, the user's call: what its plan had done
by then, the rest moved to 0.4 above. Its notes are `docs/releases/v0.3.0.md`. What follows
is the record of how 0.3 was reached.

**The 0.3 plan**, set by the user on 2026-11-18, with a seventh part added on 2026-11-29. Of
the first six, the first three and the last are
new roadmap milestones (§19), each with its criterion there. Not in 0.3, by the user's call the same day:
hot reload (M13), the web (M18) and a voxel game as the release's proof.

1. **Threads (M19).** T-0245 reviewed D-0096, and r144 settled the rules in §22. T-0011
   implements them, including atomic `Rc` and `Weak` counts in parallel programs (§22.4).
   T-0247 (thread-local drops), T-0038 (synchronized memory tracking), T-0246
   (safe `TypeMap` storage) and T-0011's `Atomic<T>` and `Mutex<T>` are done, and so is `spawn` with `Thread` (D-0117), safe with `Send`, `Share` and `#[main_thread]`
   (T-0264), `parallel { … }` with `lends` (T-0265), `parallel for` (D-0120, r153), and the
   pool of workers that runs both (r154), and `spawn` of any number of arguments through
   type parameter packs (D-0121, r155, T-0269), which made `spawn!` unneeded. There is no `Arc` (T-0001 dropped):
   `Rc` itself has atomic counts in a program that runs anything in parallel, and crosses into a
   block or a loop checked by type (T-0266, r157). A caller keeps what a function `lends` apart from
   its other arguments (T-0268, r158), and the aliasing matrix (T-0274, widened by T-0276) tries
   every pair of places against every rule that keeps two apart.
   ThreadSanitizer runs every threaded program in CI and fails `master` on a report (T-0248),
   and so does `tools/fuzz_parallel.py`'s fixed seed (T-0277); between them they found seven
   holes on 2026-11-28, all fixed, and one false refusal (T-0281), fixed too. An `if let` or
   `or` on an `Rc` takes no guard where nothing can replace the handle (T-0002). The proof is
   `ecs` running its systems in parallel.
2. **Working with an agent (M20).** An agent given the repository's URL installs `dz`, makes a
   project and works with no network after setup. T-0250, the guide such an agent reads and
   the README's line to it, kept apart from the compiler's own `CLAUDE.md`; T-0064, `dz new
   --agent` and `dz agent init` (a plain `dz new` writes no agent files); T-0249, `dz doc`,
   the documents inside `dz`; T-0061 (`dz api`), T-0063 (`dz query`, references and rename),
   T-0066 (parseable test output), T-0065 (checking a game headless), T-0059 (diagnostics for
   Rust and C++ habits); T-0252, an eval that measures it. T-0251, done, makes the website's spec,
   decisions and roadmap page (`docs/roadmap.md`, which this plan's changes go into too) come
   from this repository.
3. **MSVC (M21).** `dz build --cxx cl` uses Visual Studio from a regular shell. T-0253
   covers the driver, T-0254 the runtime, T-0255 arithmetic and loop semantics, and T-0256
   the Windows CI job. T-0260 tracks the remaining dependency on named return value optimisation.
4. **Doc tests (T-0067)**, in M20: once the docs ship inside `dz` for agents to copy from,
   every snippet in them compiles. Done 2026-12-06, as a check in the compiler's own suite.
5. **Editor speed (M9):** T-0023 (incremental analysis, done 2026-12-06: a keystroke on the
   roguelike ~31 ms to 13.5 ms release), then T-0428 (the program's own generics instantiated
   on every keystroke), T-0429 (a kept layer can say less than checking afresh) and T-0025
   (`std` checked once per process, not in every one).
   Agents and the LSP both run analysis constantly.
6. **Placement finished (M22)**, added by the user the same day: what §14.6 still says is
   not done, so that it no longer says "not yet". T-0120 (owner arenas for a container
   cleared all at once; it needs a program whose container holds owning values cleared every
   frame, to measure against the heap), T-0141 (`virtual`/`override` result placement), T-0147 (more
   skipped drops), T-0142 (by-value parameter placement across modules), T-0201 (a list in a
   region grows in place), and T-0143 (no heap: `#[no_heap]` on a function or a module,
   reaching into what it calls, the user's choice of 2026-12-01, which M17 then builds on).
   T-0139 (frame regions) was parked on 2026-12-01, out of 0.3: no frame needs one yet.

7. **A large program (T-0138)**, added by the user on 2026-11-29, taking the suggestion of a
   review of the project that day, and put ahead of M21 and M22. The largest Dazzle program
   is a few hundred lines a file, and ties, `kills` clauses and placement have not met one
   the size of a real game. Ten thousand lines or more, what hurts recorded as tasks. It
   decides T-0137 (how exact a clause must be), and it is the program T-0120 waits for. The
   voxel game stays out, and this is no release's proof; which program it is, is the user's
   choice. With it, from the same review: T-0305, six spellings that do two jobs, to settle
   with T-0070 before 0.3, each row the user's call; and the diagnostics the review met,
   T-0302, T-0303 and T-0304, in M20.

**Where 2026-11-30 stopped:** the roguelike is on `master` (T-0311), and T-0138's "Next" says
what follows. Two of the three proposals it led to are decided: T-0137 (r174, a `kills`
clause is the most a function may kill) and T-0313 (r175, a container may hold views).
T-0314 is decided too (r177): a tie path goes on past a map's entries, and a payload's kill
is still written.
T-0321, a hole in the ties check found on the way, and T-0322, what r175 left, are done
(r176). T-0308, the small things the roguelike met, is done, and so are what it led to: T-0325,
a struct's methods in `impl` blocks across its module (D-0139, r180), and T-0324, a second
hole in the ties check (a view taken through a result with no `in` survived a kill). So is
T-0326, a `defer` that read a variable moved after it. The website is two versions of the
docs now, 0.2 at the root and `master` under `/next/`, and decisions changed since they were
made say so (`revised:`). CI on `master` is green on every job (548f259).

**Where the evening of 2026-11-30 stopped, and what is next.** `kills` clauses were
analysed and made lighter: `dz fix` writes `kills self` from four paths, a caller that needs
less is offered the narrower clause (T-0328, D-0142, r183), and the editor shows what a body
kills beside a clause that says more (T-0320). The roguelike's 23 long clauses are collapsed.
Three things are written down ready to build, none needing a decision, in this order:

1. ~~**T-0329**~~, done 2026-12-01: an untyped method value follows its clauses, and a call
   through any function value now hands a container of views what its `sends` gives it.
2. **T-0138**, the roguelike toward 10,000 lines: quests (done 2026-12-01: `look` gained
   one path and nothing above it changed, as D-0142 said), spells the player aims (done
   2026-12-01: one `kills self` where its neighbours have it, and the window's clauses
   followed its renamed field), and the window's menus and a game over screen with the
   replay (done 2026-12-01: two worlds in one function cost nothing; the frame loop
   allocates on the heap again, T-0334). Next is measuring the build, then what comes
   toward 10,000 lines, chosen from what the three found: its "Next, from 2026-11-30".
3. ~~**T-0330**~~, what D-0142 and the hint leave: rows 1–6 done 2026-12-01, row 5 seen in
   VS Code on Windows. Only row 7 is left, which waits for a program outside the repository.

Suggested order, as of 2026-11-29: finish M19's open rows. Then T-0138, with M20 beside it,
since the program is where an agent's diagnostics are tried; T-0252's hand run early, as the
nearest thing to someone outside the project writing Dazzle. M21 and M22 after T-0138 has
said what hurts, since both finish something it may change. After M19, no new language
feature until T-0138 has run: the spec went from r143 to r169 in the twelve days after 0.2.

**0.2 is released (2026-11-17, `v0.2.0`, at r143)**, the user's call once every part of the
plan below was done; its notes are `docs/releases/v0.2.0.md`. The sections below are the
record of how 0.2 was reached.

**Done 2026-11-15: values move by default (T-0235, D-0106, r135)**, decided by the user and
put ahead of the performance work, so that work and the new benchmarks are written in the
new language: `move` is removed, plain data copies, and every other copy is written
`a.clone()`. Next:

**Run time and memory against C++**, set by the user the same day, ahead of the rest of
0.2. T-0234 measured that the benchmarks' gap is not the cost of safety but the
shape of the generated code, and fixed two causes. The rest, largest measured gain first:

1. T-0222, the generated code's shape, is done (2026-11-15): struct literals by position,
   a `let` assigned by the branches of its `if` or `switch`, and an optional's value named
   in place were worth 5 ms on clang++; g++'s 40 ms was the runtime's optional, now built
   and assigned from its value by reference, with no payload built while it is empty.
   `raytrace` is 0.97× its C++ half on g++ and 1.06× on clang++, from 1.07× on both. Left:
   clang++'s 25 ms, which is the layout of the types, not the shape of the code.
2. Done 2026-11-16, measured by instruction counts since the machine was busy: T-0220, a
   location is a constant of its function and the runtime's checks take it by `const&`;
   T-0225's float text, `std::to_chars`' own text where it is already D-0101's; and the
   union half of T-0231, a variant built in place and a moved-from union left in its plain
   first variant. `expr` 1.04× → 0.96× on clang++, `json` 0.99× → 0.96× on clang++ and
   1.06× on g++, `words` 0.86× on both; instructions down up to 14%. Found on the way:
   T-0236 (fixed) and T-0237, a payload field's default, the user's call.
3. T-0231 is done (2026-11-17): of the five moved-from values `json`'s convert loop
   destroyed a record, the `or` holder, the returned literal's temporary and the field's
   default go; `json` -1.6% / -3.0% instructions on clang++ / g++, 0.92× and 1.05× its C++
   half. The last two, one call each a record, are not worth a task.
5. `json`'s reflection, the user's choice of 2026-11-16: the writer stays reflective and
   works out each type's plan once (T-0225); `json` is 0.93× on clang++ and 1.06× on g++.
   `main`'s region (T-0233) is kept: measured again on 2026-11-16, without it `json` is no
   smaller and 1% slower, the cost T-0233 found gone with r134 and r135.
6. T-0165 is done (2026-11-17): `words` in regions runs fewer instructions on both
   compilers and is 2% faster on clang++; g++'s 3% the other way stays with every
   allocation put back on the heap and goes without LTO, so it is g++'s layout of `main`,
   not the regions. T-0172 is done (2026-11-17): `ecs`, an ECS library and a battle on
   it in Dazzle, C++ and Rust (three ways), the user's design: a real library, no outside
   ones. It needed a `Box` of an abstract base (fixed) and found T-0238 and T-0239. First
   1.35× and 1.41× its C++ half, 1.14× and 1.09× with T-0240 (`[[noreturn]]`, and a query
   whose `get` inlines), 0.70× and 1.02× once `#[inline]` inlines every call (r137, D-0107).

**Done 2026-11-14: T-0147's `format!` row**, the user's first choice of 2026-11-13. A
`List<String>` filled with `format!` text in its region now skips its drop, so the user's
example in T-0147 is wholly in the region; T-0147's other three rows stay open, not in 0.2.

**The 0.2 release**, planned with the user on 2026-11-09. Six parts, roughly in this order;
the stdlib and the benchmarks go together, since the new programs show what `std` lacks:

1. **Bugs in the generated C++ and the tools.** Done 2026-11-14, with the two found since,
   T-0205 and T-0212: a local or member named like an item (T-0121), a field default calling
   a later function (T-0167), the shim moved to `dz::rt` (T-0034), a stale error's message
   caught (T-0053, r123), `as` below prefix operators (T-0161, r124), array literals keeping
   their comments (T-0092), a field and a method of one name refused (T-0205, r122), and a
   reference refused as a container's element (T-0212).
2. **Build times.** The C++ compiler is about 90% of a build. T-0102 is done
   (2026-11-09): each generated file has a cached object, so an unchanged `std` is not
   compiled again. T-0180 holds the targets for 0.2 (a debug rebuild under 0.5 s, a clean
   release build within twice C++'s), both met on Linux on 2026-11-09 by a precompiled
   header (T-0181), one `std` for every project (T-0182), the LTO fallback remembered
   (T-0183) and imported headers kept on disk (T-0101): a build from clean now costs what a
   one-line change does, 0.29–0.35 s in debug (C++: 0.28–0.47 s), and a clean release
   build is 1.1–1.6× C++'s.
   T-0184 (emitting less) is not needed for them. Left: T-0012 (build time at scale), T-0103
   (stale generated files and objects; done 2026-11-14 with T-0194) and T-0025 (`std` checked in every analysis, now
   the largest fixed cost of a build after the C++ compiler; its ownership half is done,
   2026-11-14, a small program's analysis 58 ms to 40 ms; the same day `std`'s C++ is kept
   between builds, its checked layer is no longer copied, and its files are parsed on every
   core, and two bugs went with them, the compiler asked `--version` three times a build and
   a stamp that never settled: a rebuild whose C++ did not change 136 ms to 57 ms; and a
   regression from T-0214, a debug build of 100 modules from clean 8.1 s to 12.0 s, undone
   by keeping instances' `#[inline]` bodies out of debug builds' headers. Only its
   type check is left, ~11 ms, which needs the checked layer on disk, a design of its own;
   not in 0.2). T-0012 (done 2026-11-09)
   measured a generated 100-module project: Dazzle is 11× C++ from clean and far behind
   after an edit, for three reasons, T-0185 (instance bodies in headers, the largest),
   T-0186 (the up-to-date check) and T-0187 (phases that grow faster than the program).
   T-0185 and T-0186 are done the same day: 100 modules from clean 60 s to 12 s (C++: 5 s),
   an edit 15 s to 6 s (C++: 1 s). T-0187 is done (2026-11-11): Dazzle's own phases now
   grow with the program, 4.5 s to 1.9 s at 100 modules, so nothing changed is 2.1 s and an
   edit 3.3 s; the rest of an edit is re-analysing what it did not touch (T-0023). Then, from
   a plan the user approved the same day (incremental builds, in stages, each its own
   commit): T-0192, a build with nothing changed checks a stamp and skips analysis (2.0 s to
   5 ms at 100 modules); T-0191, a module's instance bodies in a file of their own; T-0193,
   a test that an incremental build equals a clean one; T-0195, the edited module compiles
   from its own header, precompiled (a leaf edit's C++ 0.91 s to 0.24 s); T-0196, a debug
   build links with `mold` or `lld` when one is installed; T-0197, an edit re-runs
   ownership, instantiation and emission only for the modules it can affect (a leaf edit
   at 100 modules 2.45 s to 0.88 s, against 1.1 s for `make`); T-0198, a body-only edit
   to a module others depend on leaves them as they were (the root's, 2.32 s to 0.88 s,
   against 1.0 s). The plan is done; what is left of an edit at scale is placement and the
   front end over the whole program, T-0023's ground. A build from clean at scale was still
   2.5× C++'s, profiled the same day as T-0199: clang++ parsing module headers, twice per
   module, full of every `List` instance's methods. Its first fix, a module's two files
   compiled as one when the build has more files than cores, took 100 modules from 13.2 s
   to 9.0 s, and its second, an instance declaring only the methods the program calls, to
   7.2 s (C++: 5.2 s). The C++ compiler is now about C++'s; the rest is Dazzle's phases.
   T-0190 is done (2026-11-14): its g++ half gave an optimised g++ build the inline budget
   of an `inline` function (the benchmarks run 6-17% faster), and its other half, compiling
   only the methods something calls, came with T-0199. T-0189, found on the way, is fixed: the
   runtime's `destroy` of a word ended its lifetime, and g++ deleted `String`'s store to it.
3. **The stdlib.** `BinaryHeap` (T-0175, done 2026-11-14, r125: the largest first, with
   `Reverse<T>` for the smallest, D-0098; `astar` uses it), `Deque`
   (T-0176, done 2026-11-14, r126) and `BitSet` (T-0177, done 2026-11-14, r127); `str[a..b]` (T-0098, done 2026-11-14, r129, D-0100: arrays, slices and `List` cut with `[a..b]` and `slice` and have `get`; text says its unit, `cut_bytes` or `cut_chars`, and `len()` counts characters); then `indexed()` (T-0037, done 2026-11-17, r138: a value outside a loop head, `xs.indexed()` on a container and `Indexed(it)` on an iterator) and
   generic trait methods (T-0007, done 2026-11-17, r139, D-0108: not through a trait object); then whatever the benchmarks and the ImGui panel miss.
4. **C++ interop: Dear ImGui in the SDL3 scene** (T-0171), the ImGui half of T-0010, with
   what it needs on the way: overloaded free functions (T-0016), variadics (T-0008, done
   2026-11-17, r143, D-0111: a printf-style function takes one text, passed after `"%s"`),
   enum variants (T-0048, done the same day: reflection lists them; a `switch` stays
   closed). Done. No Jolt. Then a C++ namespace reached as a module of its own,
   `ImGui::Begin` rather than `imgui::ImGui::Begin` (T-0179, added by the user the same
   day; done 2026-11-17, r141, D-0109: the dependency lists the namespaces it names bare,
   `imgui = { cpp = "imgui", namespaces = ["ImGui"] }`, and a name already taken is
   `DZ0318`; the hint toward the short form is T-0243, for 0.3).
5. **Benchmarks.** Two whole programs against C++, `json` (T-0173, done 2026-11-14: 1.16×
   on clang++ and 1.31× on g++, with floats written in full, r130, and `loop`, r131, the
   user's decisions on what it found; the rest was T-0225, done 2026-11-17 at 0.92× and
   1.01×) and `raytrace`
   (T-0174, done 2026-11-14: 1.07× its C++ half on both compilers, from 1.25× on clang++,
   once private functions were `static` (T-0221), a literal on the left typed as the right
   operand and a union's `switch` ended in `else`; the rest is T-0222); an ECS against Rust and C++, a simple one of a few hundred lines, showing a
   query inside a query (T-0172); and the generic-instantiation pair with numbers tracked
   over time (T-0075, done 2026-11-17: `generics`, 0.85× and 0.93× at run time and 1.3–1.4×
   to build from clean; every recorded run in `tests/bench_programs/HISTORY.md`, and a
   run compared with the last). The other programs get no Rust half.
6. **The release.** Done 2026-11-17: `v0.2.0`, its notes `docs/releases/v0.2.0.md`, which
   the release workflow adds to the GitHub release; packages (T-0077) made it in. Planned as:
   Release notes from the §21 rows since r117 (0.1's revision), and
   packages (T-0077) if there is time, otherwise 0.3. The version stays 0.1 and nothing is
   tagged until the user asks. **The notes must also cover build times**, which §21 does
   not hold since they are not a language change (the user asked for this on 2026-11-09):
   per-file cached objects (T-0102), precompiled headers (T-0181), `std` compiled once per
   machine (T-0182), the LTO fallback remembered (T-0183) and imported headers kept on
   disk (T-0101). Take the numbers from T-0180 and `tests/bench_programs/RESULTS.md`: a
   debug build from clean went from 0.76–0.89 s to 0.29–0.35 s, the same as the C++
   versions (0.28–0.47 s), and a clean release build from 2.3–2.8× C++'s to 1.1–1.6×. And
   the test suite: `cargo test -p dz` went from 77 s to 51 s (112 s to 88 s from cold),
   about a third less CPU, since no test compiles `std` any more. And T-0012's numbers at
   scale (`tests/bench_programs/SCALE.md`): a 10-module project's build went from 9.7 s on
   every build to 0.5–1.6 s; and at 100 modules (51 000 lines) from clean 60 s to 12 s and an edit
   15 s to 6 s, against 5 s and 1 s for C++ (T-0185, T-0186); and with T-0187 from clean
   9.5 s, nothing changed 4.8 s to 2.1 s and an edit 3.3 s, and Dazzle's own phases of a
   small program 13-21% less; and with T-0192 a build with nothing changed 5 ms (`make`:
   50 ms); update with the rest of the incremental-build stages.

Not in 0.2: the placement gaps below (T-0141, T-0142, T-0147), which keep memory on the heap
but are not safety holes, and the ten-thousand-line game (T-0138). T-0150 is done, by
D-0097's homes (r119, T-0200).

**Memory placed by the compiler, then safe code made sound**, chosen by the user on
2026-11-01. Automatic placement matters most (T-0117 and what follows it), and threads can
wait (T-0011 stays in v2). A review that day found safe programs that still reach freed
memory. D-0094 proposes the rules that close each hole, for the user to decide. The order
proposed:

1. T-0117 is done (2026-11-02): the gate kept regions. Peak memory, the loop and safety
   pass; with r105 in, `astar` and `words` are faster than the heap, and `expr` is even,
   its parser nodes kept on the heap by the loop rule.
2. The holes the placement check shares, since a placement is checked like a reference:
   T-0123, T-0124, T-0125 and T-0127 are closed (r103), and T-0131 makes a wrong placement
   show in tests (all 2026-11-02).
3. Frame regions (T-0139) turned out not to be needed yet (2026-11-02): the function
   called each frame already has its region. Two gaps that kept frame data on the heap are
   closed instead (`format!`'s text, and a value handed to a parameter that stays in the
   call), and a field replaced every frame joined T-0120. T-0119 is done (r104,
   2026-11-02): ordinary code names no allocator, and a container reads where it was
   placed as `#placement`. The speed hand-placed `Temp` gave `words` and `expr` waits
   for T-0145 and T-0146. T-0118 is done (2026-11-02): a drop that only frees is skipped
   when its region frees everything the value owns; the cases it still leaves are T-0147.
   T-0145 is done too (2026-11-02): a value stored into a local container is built where
   the container lives, so a `List<String>` filled in its region skips its drop. T-0149
   and T-0140 are done (r105, 2026-11-02), asked for by the user before T-0117's gate since
   they change what it measures: a map filled under a lookup that found nothing, `format!`'s
   text in a loop and a program's own container keep their values in the region, and a copy
   is built where it is placed. `words`' keys and `expr`'s names are now in `main`'s region.
   A container lent to a function is left as T-0150, a design question. The user's idea of
   a checked marker for a drop that only frees is T-0148, for later.
4. The rest of D-0094, decided in full on 2026-11-03 (r107) and to be built: T-0128,
   T-0129, T-0126, T-0130, T-0135 and T-0136 are done (r108–r112, 2026-11-03), and so is
   §1.1's promise (T-0160, r113), with the hole found on the way (T-0163, statics dropped
   at exit); then its tests: the sanitizer job is done (T-0132), then T-0133 and T-0134;
   and the placement gaps (T-0141, T-0142, T-0147, T-0150). T-0146 is done (2026-11-04):
   a value that holds the one it replaces, a parser's tree, keeps its region.
5. A game of ten thousand lines (T-0138), before deciding how exact a clause must be
   (T-0137).

**M12, the stdlib**, chosen by the user on 2026-09-13. Its criterion — a small raylib game
with no C++ of its own — is met: Breakout, 2026-09-15 (`examples/breakout`, its rules played
headless by `tests/run/breakout_sim`). The order the user set on 2026-09-15 is done through
r57 (stderr, `Time`, generic methods, `Random`, `Path` and `File`); what follows is chosen
from M12's open tasks. Later, by the roadmap: fetched packages (M16), hot reload (M13), and
the release workflow and installer (T-0076).

**When asked what there is to work on**, answer from any open bug first (`CLAUDE.md`), then
what 0.6 moved to 0.7, at the top of this section, until the user sets 0.7's plan. Other
milestones' open tasks come after.

## A task file

```markdown
---
id: T-0050
title: Associated-type projection
milestone: M12
status: open
kind: deferral
area: checker
filed: 2026-11-08
where: `dz_check/src/check/for_loop.rs`, `iterate_item`
---

What is missing or wrong, why it matters, and what has been tried.
```

**The body is written for someone who has not met the problem.** The title is a reminder;
the body is the explanation, and it is what the backlog's link leads to. Four things, in
this order, each under a bold lead-in so a reader can skip to the one they want:

1. **What it is** — the feature or the defect, *spelled out*, with a short Dazzle snippet
   showing the refused or wrong form and the working one beside it. Do not assume the reader
   knows what the title's words mean: "format specifiers" meant nothing to the user who had
   to choose whether to schedule it, and that is the bar to clear.
2. **Why it matters** — concretely, in terms of a program someone would write. "A game needs
   it for X" beats "it is a gap". If it does not matter much, say so: a row that admits it is
   low value is more useful than one that implies everything is urgent.
3. **Why it is this way** — for a deferral, what was tried and what blocked it; for a
   feature, why it has not been built. Name the diagnostic code where there is one.
4. **What it would take** — the files and functions, and the **decision the user has to
   make** if there is one, with the options and what each costs. Say explicitly whether it is
   a language change (a §21 revision row and usually a `D-NNNN`) or only compiler work
   (`docs/log/`).

Link related tasks as `[T-0050](T-0050-associated-type-projection.md)` — a relative link to
the sibling file, so it is clickable from the backlog and in an editor. `check` verifies every
`T-NNNN` and `D-NNNN` mentioned anywhere under `docs/` exists.

**`filed:` is the day it was filed**, which `new` writes: a session starts with the bugs filed more
than three days ago, and git cannot date them in a shallow clone. A task from before it has none.

**Do not quote the `title:` value.** `header` splits on the first colon and keeps the rest
verbatim, so backticks and a second colon are fine as they are; quotes would become part of
the title and appear in the backlog.

| Field | Values |
|---|---|
| `milestone` | a row of the roadmap, spec §19 (`M9`, `M12`, …), `v2` for after the first release, or `none` for not scheduled. A milestone is a group of tasks; when milestones become versions, that mapping goes in §19 and no task changes |
| `status` | `open`, `done` (add `done: r65, 2026-10-22` — the revision or commit and the date), or `dropped` (add a line saying why) |
| `kind` | `feature`; `deferral`, something the code knowingly postpones; `design`, which changes the language and is the user's decision (it gets a decision file and a spec §21 row); `bug`, anything wrong in what is built: a crash, wrong output, valid code refused, a regression in speed or memory. One open more than three days is fixed before the plan, and the SessionStart hook `tools/hooks/old_bugs.py` lists it |
| `area` | free text, kept to the words already in use: `ownership`, `text`, `generics`, `interop`, `checker`, `codegen`, `stdlib`, `macros`, `resolve`, `editor`, `bench`, `packaging`, `concurrency`, `tooling`, `llm-tooling`, `language` |
| `where` | for a deferral, the file and function that postpone it |

**Rules.**

- **Done is a status, not a deletion.** Set `status: done` and record what was built in the
  milestone's file in `docs/log/`. Done tasks are how a milestone, and later a version, says
  what it contains.
- **A deferral has a comment in the code naming its task** (`// deferred: T-0034`), so
  either end finds the other. Comments written before tasks had ids name the milestone.
- **Before claiming a milestone is complete**, `python tools/track.py tasks --milestone M…`
  must print nothing, or every row left must be moved to another milestone with the user's
  agreement.
- Ids are never reused or renumbered; `new` takes the next free one. Free means free on every
  branch, local or a remote's, and in every worktree's folder, files not yet committed
  included, so two sessions filing at once on this machine never take one number. A number
  filed on another machine and not yet pushed is not seen: pull before filing.
- **A task whose code spans several files keeps a "Where the code is" table** near the
  top: each piece, and the file and functions that hold it ([T-0107](T-0107-design-ties-kills-clauses-compiler-placed.md)
  has one). Whoever works on it updates the table in the same change that moves the code, so
  the next session reads where to work instead of searching for it.

## Out of scope for good

Not tasks, and not deferred: lifetime parameters — a tie belongs to a type, never to a
struct that holds references (§6.7, D-0091), and a reference lives only where references
live, a view struct included (D-0003, D-0093); a raw `^T` is the programmer's problem, inside
`unsafe` (spec §1.1) — and function overloading until a later language version (D-0005).
