# Tooling — build modes, `dz test` (M14), `dz bench` (M15), CI

Part of the build log in `docs/log/` — what was built and decided, kept as the record. Open work is in `docs/tasks/`; nothing here needs reading to decide what to do next.

## A view type that asks for a deeper one of itself is refused, and the check ends (T-1621; 2027-01-01)

`Kept<Kept<I>>` from a function of `Kept<I>` has no end, which is `DZ0536`, and a view struct whose fields are made of `I::Item` never had that answer: what the implementation chose was worked out anew for each that asked, twice at each
level. It is kept with the table now, but for the types that compare equal and are not the same.

## `std` is lowered once for every program (T-1578; 2026-12-30)

`std`'s objects have come from the per-user cache since T-0350, but each build from clean still
lowered its 870 functions to the C they were compiled from, the same text every time. The
pieces an edited build keeps of a module it does not lower (`reuse.rs`) are what was missing, so
they are now kept for `std` in that cache too, and a build that would lower every module takes
them: 25 to 35 ms off a build from clean, `load_once` from 130 ms to 105.

What took the care was the key: which of a program's own code `std`'s C depends on. Six unlike
programs had the same `std.c`, but one can differ where placement decides for `std`'s bodies by
an implementation of its traits, where a program inherits from a type of `std`, where its `Rc`s
count with atomics, and where a method of its own closes a cycle of `#[inline]`s. Each is in the
key, so such a program has pieces of its own. Type numbers were the other worry: they are the
program's, but no function of `std` reads one, and a build where one did would leave nothing.
Every program of the corpus was built from the cache under `DZ_INCREMENTAL=verify`, which also
found that a `--profile` build after an edit left dead drops out of the glue.

## A `#line` names its file once in a body (T-1578; 2026-12-30)

The suite run with 0.6.0 found builds from clean 10 to 25% slower than 0.5's and twice as
large in memory. Half of `std.c` was `#line`s, and two in three of them repeated the one
before with its whole path, since T-0739 anchors each C statement to its line. The first in a
body now names the file and the rest are `#line N`, which keeps it. That is a third less C
and 4% off a build; the programs are the same. Why the memory is mostly huge pages, and is
left, is in the task.

## A project's folder cannot turn link-time optimisation off (T-0498; 2026-12-14)

The task said a space broke clang's ThinLTO link. It was a comma: the benchmarks' copies
were in folders like `parse, 32 B`. The cache's path went to the linker through `-Wl,`,
which cuts its argument at every comma, so GNU `ld` was handed ` 32 B/build/c/obj/thinlto`
as a file to link. A space was always passed whole. The cache now goes through `-Xlinker`,
which passes one argument as it is, on all three spellings: the LLVM plugin's
`cache-dir=`, macOS's `-cache_path_lto` and `lld-link`'s `/lldltocache:`. The failed link
had written the `no-lto-…` marker, keyed by the compiler and its flags alone, so every later
release build with that clang went without LTO. The key now has the project's C folder too,
the one input of the link that is the project's.

## A binding of a bare number takes its first use's type (T-0475 part 2, r250; 2026-12-10)

The user chose part 2: `let k = 7` then `take(k)` wanting a `u64` makes `k` a `u64`.
The checker types a body in one pass, so it is not unification: the first check records,
for each binding noted as literal-typed, every use that wants a number type (`expect`, an
operator's other side when that side is not itself a literal or such a binding, an
assignment's value), and arithmetic of such bindings and literals alone stands for them, so
`take(t + 1)` wants of `t`. Where the first use, by source position, wants a type the
number can take and that is not its default, or a later use disagreed, the body's output is
dropped (its diagnostics, optionals and `Hir` body) and it is checked again with the
literal given that type, as if written there, so the overflow check is the literal's own,
with a label at the use. A body with no such binding is checked once; one typed by another
binding (`let b = 0` compared with it) takes another pass, at most four. An index's
expected type is only a hint for a literal, so a hint passed to an expression is not a want:
only `expect` is. Part 1's `dz fix` path became dead, since a use the number could take
now types it, and is gone: what remains of its message is for a float wanted of a range and
an integer of `1.5`, with no edit.

## DZ0501 points at the literal that made a binding `i32` (T-0475 part 1; 2026-12-10)

`for t in 1..20 { take(t) }` with `take(u64)` said "write `... as u64`" at every use. Now
the error has a second label at `1..20`, "`t` is `i32` because `1..20` had nothing to type
it", the help says to type the literal (`for t in 1u64..20`, `let k: u64 = 7`), and the
edit is offered there. `dz fix` applies it where it is certain: every read of the binding
was reported wanting the one type, none is in a closure (whose reads go through a capture
and are not counted), and the literals fit that type (`let big = 300` wanting a `u8` is
left). The checker keeps `literal_typed` per body, reads by span since a probe checks an
expression twice, and settles it in `finish`, checking the reports are still there, since a
probe's are truncated. Reads inside a closure, and `k + 1` as the value that mismatches,
keep the old help. Part 2, typing the literal from its uses, stays the user's call.

## A location names its file relative to the root project (T-0188, r242; 2026-12-10)

`#file`, `#location` and so a panic's "at" named the file as the project's path was given:
`dz run game`, `dz run /home/me/game` and `dz run .` printed three paths, and since every
generated file holds them, building one project by two spellings compiled every file again
(T-0012 found it). The user chose the path relative to the root project's directory.
`Gen::location_path` in `dz_c/src/lib.rs` makes it once per file, both paths made absolute
first, with `..` for a dependency beside the project and the name as it is for a file with
no place on disk (`std`'s); the lowering's `location_file` is what `#file` and a location
write. `#line` keeps the path the debugger needs.

## The ECS example's query looks each pool up once (T-0519, M15; 2026-12-09)

T-0436 made the benchmark's query test and fetch each pool with one lookup, and left
`examples/ecs` as it was: `contains` for every pool in `seek`, then `fetch(entity)` for
every pool again in `get`, six lookups per entity found by a query of three components
where two do. An ECS benchmarked against Odin, Goose and Valk outside this repository was
modelled on the example and ran 1.37x slower until its query was rebuilt the benchmark's
way. The example now has that design: `find` keeps each pool's row for `fetch`, and the
pool walked, marked once when the query starts, answers from the query's row. Same output,
same tests. T-0520 proposes the language change that would make the plain version fast.

## `DiscardVirtualMemory` declared for MinGW and TCC (T-0497; 2026-12-09)

The Windows half of `pages_discard` calls `DiscardVirtualMemory`, which is Windows 8.1's.
MinGW's headers declare it only when `_WIN32_WINNT` is at least 0x0603, and they default to
Windows 7's 0x601, so gcc warned of an implicit declaration in every program's `dz_rt.c`.
TCC's Windows Server 2003 headers do not declare it at all. CI's Windows rows build with
clang and MSVC, not gcc, so it was found locally, where five tests that hold the runtime
warning-clean failed. The runtime now declares it itself under `__TINYC__`, or `__MINGW32__`
below 0x0603, as it already does for TCC's missing SRW locks. Both import libraries have
the function. It does not set `_WIN32_WINNT` itself: that would change everything else
`windows.h` declares, and clash with a user's own `-D_WIN32_WINNT`.

## A C++ wrapper's object is renamed into the cache patiently (T-0507; 2026-12-09)

Under `cargo test -p dz` on Windows, four C++ wrappers compiled and then failed to be
renamed into the per-user cache, the object and its `.d` file both, and `dz` stopped with
`cannot write …\wrap\std-<key>\<unit>.o` and left the two temporary files behind. Nothing
was in the way at the destination, so the new files were held open, as the virus scanner
and the search indexer hold a file just written; the error itself had been thrown away.

`shared::rename` now tries again for up to 2 s while Windows refuses with "access denied" or
a sharing violation. The wrappers' `run` goes through it, does not rename onto an object
another build already put there, always removes its temporary files, and says what the OS
said when it still fails. `shared::replace` uses it too.

It was not reproduced here: the three failing tests, together on an empty cache, compiled
about 3,300 wrappers without one rename failing. The failures came under the whole suite.
With the fix, the whole `cargo test -p dz` passed on Windows from an empty cache, 3,959
wrappers compiled, with no temporary file left behind.

## A shared C folder used again counts as recently used (T-0496; 2026-12-09)

A benchmark run on Windows with `cl` once failed to link, `LNK1181` on
`c/std-1c05a8404665c071/dz_rt.obj` in the per-user cache (T-0350), and the folder was found
empty partway through the run. The run passed when started again. Pruning is the only
thing in `dz` or the bench scripts that deletes in the cache, and it spares any folder used
within the hour, so the folder had to look unused. It did: `dz` marked a folder used by
writing an empty `used` file over the empty one already there, and on NTFS that does not
move the file's time. Two builds 5 s apart left it at the same millisecond. So every folder
looked last used when it was made. Once it was an hour old, and 48 folders had been made
since, the next build to make one pruned it, even while another build was linking from it.
A run that builds several `dz` binaries makes folders quickly.

- **`used` has its time set** (`File::set_modified`), on every platform, by one `open` that
  both `c_object_dir` and `wrap_dir` now go through. The test that pins it,
  `a_folder_used_again_counts_as_recent`, ages a folder's `used` by two days, opens the
  folder again and prunes to nothing. It failed on Windows with the old write.
- **A folder with no `used` does not count among those kept.** `remove_dir_all` on Windows
  can empty a folder and fail to remove it: 50 of the 80 `std-*` folders in that cache were
  empty, and each took one of the 48 places by its own time. Now an old one is removed
  again, and a new one, which another build is still making, is kept without taking a
  place. A build that finds its folder emptied still works: the folder is not new, so it
  prunes nothing, and its object is missing, so it compiles it again into the folder.
- **Pruning reads a folder's time again just before removing it,** so a build that marked
  it used after the folder was listed keeps it.
- **`std-src-*` folders still count among the 48.** They hold `std`'s sources for the
  `#line`s, and every build that links `std`'s objects uses them too, so they age with
  those objects.

## Installing Dazzle is enough: T-0347 closed (2026-12-07)

Closed by the user on 2026-12-07, for 0.4. What it set out to do holds: the release
workflow's Windows job moves every compiler away (Visual Studio, the Windows SDK, LLVM,
Strawberry's gcc, mingw, msys2), checks none is left on `PATH`, and runs `dz new` and `dz run`,
each built by the bundled TCC (run 47836510531, its third, after `std`'s import was taught to
read TCC's own mingw-w64 headers with no Visual Studio). On Linux the bundled TCC builds
every C program in CI's bundled-TCC step and says what to install without the C library's
files. macOS builds with Xcode's clang, the user's call of 2026-12-06.

## Linux without the C library's development files (T-0347; 2026-12-06)

What a machine without `libc6-dev` (Debian, Ubuntu) or `glibc-devel` (Fedora) saw, tried
under `bwrap` with an empty `/usr/include` and only the run-time libraries in
`/usr/lib/x86_64-linux-gnu`, and the TCC `tools/release.py tcc` builds in `target/lib/tcc/`:
the build never reached TCC. `std` imports `stdlib.h` through libclang, which found no
`stdlib.h`, and `DZ0702` said "the C library's headers come with the C++ compiler; check
that one is installed", which sends a user to install a compiler they no longer need and
that, on Debian, does not bring the headers with it. Its help now comes from
`dz_project::libc_dev_help`, per system: on Linux the package each distribution calls them
(`apt install libc6-dev`, `dnf install glibc-devel`, `pacman -S glibc`); on macOS Xcode's
command line tools; elsewhere what it said before.

With the headers there and the libraries not, the link said "linking failed" over TCC's
`file 'crt1.o' not found`, and with `crt1.o` there and `libm.so` not, that the program's
library `m` was missing and to check its recipe. `build::libc_missing` tells the C
library's own files apart (`crt1.o`, `crti.o`, `crtn.o`, `-lc`, `-lm`, `-lpthread`, `-ldl`,
`-lrt`), in TCC's words and GNU ld's, and `cbuild::link_failed` says on Linux that they are
not installed and the same help.

Falling back to a system compiler was weighed and is not done: the headers are needed by
the analysis before any C compiler runs, so no compiler choice gets past `DZ0702`, and a
GCC on such a machine has no `crt1.o` either. Tested by `a_missing_c_library_is_told_apart`
and `the_c_librarys_files_are_named_per_system` (unit, any host), and on Linux with the
bundled TCC by `the_bundled_tcc_says_what_to_install_without_the_c_librarys_files`, which
keeps TCC out of the system's library folders with `-Wl,-nostdlib`; CI's bundled-TCC step
now runs both bundled-TCC tests. The first local Linux run of
`the_bundled_tcc_builds_every_c_program` passed.

## Rust's closure is named, and read as Dazzle's (T-0425; 2026-12-06)

The habit T-0059 left for after closures landed. `|a, b| …` used to be `DZ0203` at the `|`
and `DZ0201` at the parameter, neither saying what `|…|` was. `|` and `||` cannot begin an
expression in Dazzle, so in `parse_primary` they start `parse_rust_closure`, which reports
one `DZ0201` naming Rust's closure and Dazzle's spelling, then reads the parameters between
the pipes, a `-> T`, and the body: a block as written, an expression as `{ return … }`. The
closure is the AST's own `Closure`, so the checker sees what the fix will write and reports
nothing more. The fix, certain, replaces `|…| -> T` with `fn(…) -> T`, and for an expression
body adds ` { return` before it and ` }` after it; `dz fix` then leaves a program that
checks clean (`a_rust_closure_is_respelled_as_dazzle_s`). Half-typed closures, `f(|`,
`f(|x`, `|x: |`, were parsed by hand for a hang or a crash and gave neither.

## `dz fetch` (T-0418; 2026-12-06)

`dz fetch [path]` does what a first build does before it reads a line of Dazzle: every git
source fetched at the commit `dazzle.lock` pins, every CMake library configured, built and
installed, every library built from its recipe's sources compiled. It takes the build's
options, so `dz fetch --release` prepares a release build. The user's call, asked whether
`dz check` should stop building libraries: no, a check reads the headers a build installs
(D-0090), so it still builds what is missing and a fresh checkout checks with one command;
`dz fetch` is for doing the slow part ahead, SDL's first CMake build taking minutes.

It is `dz_project::load_for` online with `build_cmake_libraries` as its `prepare`, as an
analysis loads, then `cbuild::build_libraries_for`, which compiles the source recipes with
the compiler and flags `cbuild::build` would. The flags were inline in `build`; they are
`optimisation_flags` now, one function for both, so the build finds the objects up to date
rather than compiling them again under flags that differ by one.

It found an older bug. In a project named `.` with no `build/` yet, `cmake::location` walked
the relative build folder up to an empty path, could not make that canonical, and returned
the path as written; once the build had made the folder it returned the canonical one, so
the stamp a first `dz check .` wrote never matched again and every later command rebuilt
the library. The tests name projects by absolute path, which is why they never saw it. An
empty parent is now the current folder (`a_relative_location_whose_folders_do_not_exist_is_
made_canonical`), and `dz_fetch_builds_the_libraries_a_check_and_a_build_then_reuse` runs
`fetch`, `check`, `build` and `check` in the project's folder as `.` and asserts none after
`fetch` runs CMake or compiles a library.

## The docs by version, and decisions that say when they were changed (2026-11-30)

The user saw D-0015 on the website saying `?` may not wrap a reference, the day r179 made
`(&T)?` a type. The page was a faithful copy: r179 had recorded its change in D-0093 and
not in D-0015. Three things came of it, each the user's call.

- **The decisions left the website.** A log of what was settled on its day reads as the
  language when it is published beside the spec. The spec's `D-NNNN` cites link to the
  files here.
- **The website is two versions of the docs**, as other languages keep theirs: the latest
  release's at the root, frozen and built from its tag (spec, playground compiler and all),
  and `master`'s under `/next/` with a notice that it is not released. Until then the site
  showed `master` to someone who had installed 0.2, which is the same mistake as D-0015's,
  larger. Each page says when it last changed, and "What's new" is made from
  `docs/releases/`, with the changelog's rows since the last release on the `/next/` copy.
  The site's `CLAUDE.md` has the mechanics; its `release` branch is 0.2's pages on today's
  site code.
- **A decision changed since says so in its header**, `revised: r179 (D-0138)`, and the one
  that changed it says `revises: D-0015`; `track.py check` fails while the second is
  written and the first is not, which is the step r179 missed. An audit of all 135 decided
  decisions against the spec found 36 stale in part with no note, nearly all respellings
  (r98 to r100's views, r135's `clone`, r179's `(&T)?`); with the ones that had notes, 43
  carry the header. `docs/decisions/README.md` says what the audit did not reach.

## r179: a reference or nothing is `(&T)?` (T-0323, D-0138; 2026-11-30)

T-0305 row 1, the user's call, with text and slices following. Smaller than it looked: the
C++ runtime already had `Opt<T&>`, a pointer, and the checker, the ties walk and codegen
already handled every optional, so `(&T)?` lowered as `Optional(Ref)` ran end to end at once.
What had to change: the lowering that refused it (DZ0576, retired) and lowered it to `^T`;
r97's `optional_reference_as_pointer`, removed; the name it is shown by; `if let &v` binding the
reference it holds; the ties walk's T-0307 case reading a `(&mut T)?` result as `^mut T`
(`view_result`), and an optional reference carrying its views (`unwrapped`). `^str` and `^[]T`
were optionals inside already; they are refused spellings now, and the rule that made text
empty as `null` is gone. Migration: `null` beside or for one of these is an error whose fix
writes `none` (25 sites in the repository, applied from `--format=json`, since `dz fix` on
the whole corpus would also apply fixes the `unused` and `cppinterop` fixtures keep on
purpose); a mismatch with a written `^T` says what to write; `std`'s 28 lookups and its text
and slice results respelled. A guard that skips an already-refused value in an error message
now looks inside it (`mentions_error`), or `(&{unknown})?` was reported twice.

## r178: text is ordered; T-0305's rows settled, with their hints (2026-11-30)

- **Text `Ord`** (r178, the user's call): `primitive_implements` gives `Str` and `ConstStr`
  `Ord`, and the runtime's `str` gains `<`, `<=`, `>` and `>=`, byte by byte and then the
  shorter first, the order `String`'s `cmp` already had. A primitive's `cmp` already went to
  the runtime's `compare`, which needed only `<`. `tests/run/views_in_containers` sorts and
  compares words; `typed` passes text to an `Ord` bound.
- **A comparison C++ could not build** (found while pairing the above): `<` or `==` on two
  slices, arrays or tuples was taken for a machine comparison, as a number's is, and failed
  in the C++ compiler (`DZ0803`, invariant 7). They have no `Eq` or `Ord`, so the checker now
  says so, `DZ0531`, as for a struct without them. `tests/errors/compare_slices_arrays_tuples.dz`.
- **T-0305**, every row the user's call: row 1 changes (T-0323); rows 2 to 6 stay as they
  are, said in the primer. Two hints come with them. Row 4: `DZ0301` on a bare call of a
  method of the type whose method is being walked says `self.bump()`, with a fix; the
  resolver now keeps that type's method names (`self_methods`) beside its fields. Row 6:
  `DZ0601` on `assert!`, `error!` or another of the compiler's own functions says it is a
  function, with a fix that removes the `!` (`name_span` ends at it). Both are `dz fix`
  tests. The primer also lost "never in a container", untrue since r175.
- **D-0019** (`ignore` in two positions): kept, the user's call.

## The website's roadmap from `docs/roadmap.md` (T-0251; 2026-11-29)

The site's roadmap page was written by hand and still described 0.2 while 0.3 was being
built, and the threads tour listed three finished tasks as not built. `docs/roadmap.md` is
now the plan as users read it: a section with a `| What | Tasks |` table is a part, and a
row is done when its cell says so or every task it names is. The site's `sync.mjs` turns it
into the page, with a badge per row and part, and writes each part's open rows for a page to
import as its "not built yet" table. `track.py check` holds the format; CI does not run
it, so a bad row that gets past it fails the site's next deploy.

## Rust halves for every benchmark (2026-11-28)

Every program of `tests/bench_programs` now has an idiomatic, safe, std-only Rust half, not
only the ECS, so a ratio can be read against two languages. Held to the same output as the
C++ half, byte for byte. The default `HashMap` hasher is kept, as each language's library
used the obvious way is the suite's rule; it weighs on `astar` and `words`.

## CI runs the WebAssembly build (2026-11-28)

CI only built it, so `dz api` outside a project shipped calling `env::temp_dir`, which
compiles for WASI and panics, as the playground's own entry below had already found. It now
says there is no project. `tools/wasm_smoke.mjs` runs the build under Node's WASI: what the
playground asks (`fmt --stdout`, `cpp --no-line-directives`), a refused program, `check`,
`explain`, `api`, `query`, `rename` and `api` with no project.

## `dz api`, `dz query`, `dz rename`, test output and the language server for agents (M20; 2026-11-28)

T-0061, T-0063, T-0066 and T-0288. The point of each is that an agent stops guessing.

**`dz api`** quotes what hover quotes, so the two cannot disagree: a Dazzle declaration is
its source up to the body, an imported C one is rebuilt from the checker's types. A type's
methods are the ones completion finds, `impl`s and trait defaults included, which is what
makes `dz api str` list `split_whitespace`. `std` is the prelude module internally; its own
C header is left out. 1003 raylib declarations take 0.2 s in a release build.

**`dz query` and `dz rename`** are `dz_lsp::ide`'s `references` and `rename` with a name in
front. Asking by name matters more than by position: an agent thinks `Player::health`, and
the task's `file:line:col` alone would have made it search first. The project's own names win
over a dependency's, and a dependency's over `std`'s; anything still ambiguous is listed, not
guessed. A rename is analysed with the new texts as overlays and written only when it adds no
error. The analysis is the editor's: nothing is fetched or built by a question.

**`dz test`** exits 2 for a failed test, which was 1, the same as a compile error.

**The language server** is a plugin in the skill's folder (`.claude-plugin/plugin.json` and
`.lsp.json`). Tried against a stand-in for the API, which costs nothing: it answers the
`LSP` tool and delivers an edit's errors. An empty home never loads it, since a project's
plugin waits for the folder's trust dialog.

## The agent eval (M20, T-0252; 2026-11-28)

`tools/agent_eval.py` gives each request of `tests/agent_eval/requests.toml` to Claude Code
twice in one conversation: setup from the repository's URL, then the request. `--dz` skips
setup and installs a given `dz`, which is how a change is measured before it is pushed.

**The network cut.** The agent itself needs its API, so the sandbox cannot simply lose the
network, and a rule on what the agent may run would not hold its programs. `bwrap` gives it
no network at all, and the one way out is a proxy the harness runs outside, over a unix
socket that a relay inside offers as `HTTPS_PROXY`. The proxy's allow list is changed
between the two turns, and what it refuses afterwards is recorded. A request whose
dependency `dz` fetches at its first build (raylib) names the hosts that stay open, since the
project does not exist before the cut.

**The harness decides whether it finished**, not the agent: check, build, test, and for the
command-line requests the built program's output.

Tried with a stand-in for the agent that speaks `--output-format stream-json`: the release
installer, `git` and `cargo` work during setup and GitHub is refused after it; raylib is
fetched and built through its allowance. The real Claude Code starts in the sandbox and
reaches only its API, and the guide's build from source works with setup's hosts. **No real
agent run yet**: it needs a token.

## `dz doc`, `dz examples` and the agent guide (M20, T-0249, T-0250; 2026-11-28)

`crates/dz/build.rs` writes a table of `include_str!`s: the primer, the specification, the
decisions and the examples' text sources, without `vendor/` or `build/`. What `dz` says is
then what that `dz` does. Sections are cut at headings outside code fences, since `#if` and
`#[test]` start lines too. A search counts each section's own text, not its subsections', so
a chapter does not outrank the section that says it, and leaves out the changelog. The
WebAssembly build carries no documents: the website's playground would download them for
nothing.

The guide (`docs/agents/write-a-program.md`) gives a raylib recipe that fetches with `git`,
which was built and run from an empty folder: the examples' own recipes use submodules an
agent does not have. Installing from source with `cargo install --path crates/dz` was run
too, since release 0.2.0 has none of these commands.

**Tried on fresh agents, once each.** One given only the primer wrote a small program that
needed two things the primer did not say (`or` binds loosest; a method growing its own list
needs a `tie`). One given only the guide and `dz` made a falling-squares game with three tests,
check, test and build passing after two `dz check` failures. Its gaps: no help when a `&str`
was given to C (DZ0501 now says `as_cstr()`), the guide silent on that, `assert` not shown by
`dz new`'s own test, and bare `dz fmt` (T-0287). One trial of each is not a measurement; that
is T-0252.


## The primer and the agent files (M20, T-0064; 2026-11-28)

`docs/primer.md` teaches Dazzle to someone who knows C++ or Rust: one page of whole
programs, then what is not like either. Written from the language as it is, since the
false-friends list the task carried was from before `move` went (r135). The compiler holds
it: `crates/dz/tests/primer.rs` checks every block, so a language change that stales it
fails the suite. Three snippets were wrong when first written (an array literal for a
`List`, a bare `Empty` variant, `.len` on text), all caught there.

`dz new --agent` and `dz agent init` add `AGENTS.md` (the primer, built into `dz`),
`CLAUDE.md` (`@AGENTS.md`) and a Claude Code skill naming which command answers what; a
plain `dz new` writes none, the user's call. They warn inside the compiler's own checkout,
whose `CLAUDE.md` an agent there would load. The skill names only commands that exist:
`dz doc`, `dz api` and `dz query` join it when built (T-0249, T-0061, T-0063).

## A sweep of the backlog's bugs and holes (2026-11-28)

The open tasks that needed no decision of the user's, simplest first.

- **`while true` is a warning, `DZ0906`** (T-0226), with `loop` as a certain fix that keeps
  a label. The parser now keeps the keyword's span (`WhileStmt::keyword`) so the edit is
  exact. Only where both words are in the file: a `while` a macro wrote has its tokens at
  the invocation. `std` had eleven of them, the benchmarks and `tests/run` more; all are
  `loop` now, which `hir_typed` shows as `while (forever)`.
- **`DZ0904` had been reused.** It was `TUPLE_TOO_LONG`, retired unreleased by T-0269, and
  `BUILTIN_LITERAL` (r160) took the number again, against invariant 4. Both were after 0.2,
  so `BUILTIN_LITERAL` moved to `DZ0905` and `DZ0904` stays retired.
- **A hint, `DZ0319`** (T-0243): `imgui::ImGui::Begin` where the manifest lifts `ImGui`, with
  `imgui::` dropped as the fix. A hint is `Severity::Help`, the editor's faint kind, made by
  the new `Diagnostic::hint`; nothing else used that severity before. Not for a `[names]`
  choice written in full, which says which of two ambiguous names is meant.
- **`dz fix` rewrites an `in` clause already written** (T-0204): `FnDecl::ret_in_span` and
  `FnSig::ret_in_span` hold the whole clause, parentheses included, so `in a@home` and
  `in (a@home)` both become `in (a@home, b@home)`.
- **The remaining quick fixes** (T-0073): `: Base()` where the base has a constructor taking
  nothing it cannot default (certain), `override` for a method that redeclares a base's
  `virtual` one and an `override` of nothing removed (suggestions: each changes dispatch),
  and `&` before a binding that would copy what is not plain data (a suggestion).
- **No stack overflow on a long expression** (T-0270). A debug `dz check` overflowed
  Windows' 1 MiB main thread at twenty additions; a release one held forty. Every phase
  recurses on expressions, so the fix is not in the checker: `dz` runs every command, the
  language server included, on a thread with a 256 MiB stack, and the driver's parse
  workers get the same. It is reserved address space, committed as touched. A spawn that
  fails runs the work where it is, so no file goes unparsed.
- **An unused-dependency warning withdrawn when a `.` call uses it** (T-0026). Resolution
  sees only `::`; it now records each `DZ0313` with the module its key names
  (`Resolution::unused_deps`), and the driver drops the warning when the checked tree calls
  into that module (`withdraw_used_dependencies`).
- **`impl<T> Describe<T> for Widget` is refused** (T-0271) with `DZ0801`, "not supported
  yet", at the parameter its type does not mention. Its C++ did not compile: a call finds
  an implementation by its receiver, so `T` was never solved. Supporting it is T-0280.
- **A trait default that builds `Self` is tested** (T-0052), in `tests/run/default_bodies`.
  The receiverless form could not be called at all, `T::zero()`, `Small::zero()` and
  `Self::zero()` alike (T-0279). The user chose to make it callable, the same day (r163,
  D-0123): a new callee, `hir::Callee::TraitFn`, names the trait and the type, and is
  resolved to an implementation where the type is concrete, as a trait method is; in a
  trait's default `Self` is spelled as the trait, and each implementer's copy substitutes
  it. The resolver now leaves `Type::name` to the checker when some trait declares `name`,
  and the checker reports it (DZ0305) when no implementation gives one. An implementation's
  receiverless function had never been emitted: `impl_fn_head` took its first parameter for
  a receiver.

## Git sources and `dazzle.lock`; ImGui off its submodule (r142; D-0110; T-0077; 2026-11-17)

`crates/dz_project/src/fetch.rs` holds it all: a `Fetcher` per load reads `dazzle.lock`
beside the root manifest, gives the loader a checkout for each `(url, version or rev)`, and
writes the lockfile again only when what the load used differs from what it held, and only
after a load with no error (a source that failed to fetch is missing from what was used,
and writing then would drop its pin). The loader asks it in two places: a dependency's
`git` becomes the checkout's `dazzle.toml`, after which loading is a `path`'s; a recipe's
`git` becomes the base its `root` and every path are read against, in the pass that already
read `root`s first. A recipe that could not be fetched is still a recipe, with nothing in
it, so the one error at its URL is the only one.

**Why the system's `git`, not a library.** Every machine that builds the examples has git
already, and it brings the user's credentials, proxies and URL rewrites for free; a crate
would need all of that configured again. It runs with `GIT_TERMINAL_PROMPT=0`, so a private
repository fails with git's message instead of a build waiting on a password prompt.

**How a commit is fetched.** `git ls-remote` resolves a `version`'s tag, asking for the
peeled `^{}` line too, since an annotated tag's own id is not its commit (the first test run
checked out the commit and caught that). Then, in a temporary folder renamed into place only
when complete: `fetch --depth 1` of the commit itself, which GitHub serves; failing that,
the tag; failing that, everything. `rev-parse HEAD` must be the commit asked for.

**Why online is a load option.** The language server analyses on every keystroke and must
not touch the network; `load_for` takes `online`, which the driver sets from `Mode::Build`,
as it already kept CMake builds to the CLI (D-0090). Offline, a pinned commit already in
the cache is read, and anything else is `DZ0008`.

`examples/sdl3`'s ImGui is the first fetched recipe: same tag, same commit as the submodule
(`c1aaac65`), the panel unchanged. `crates/dz_driver/tests/git_sources.rs` makes its
repositories in a temporary folder, so it needs no network: a module by `version` with its
lockfile, a tag moved upstream changing nothing, a `rev`, a branch refused, the editor not
fetching and then reading what a build fetched, a recipe whose include dir lands in the
cache, and a missing release as one error naming both tags tried.

## `dz fmt` breaks a long array whose element spans lines (T-0333; 2026-12-01)

An array literal stayed inline whenever an element spanned lines, so four lines of text
ending in a `format!` with an `if` in it came out as one line of 250 columns. It is now
judged by the line it starts on, and breaks one element to a line past the width; nothing
else in the repository formats differently. Met in the roguelike's game-over screen
(T-0138).

## `dz fmt` keeps a comment above its `case` (T-0332; 2026-12-01)

A comment on its own line above a `case` or `default` was printed inside the next arm with
a body, or after the `switch` when only empty arms followed: the `switch` is built as a
string, and no one placed the comments between arms, so the next block the printer entered
took them. Each arm now takes them first, with `own_line_comments_before` as an array's
elements do, and so does the closing brace. The corpus test of comment order passed
throughout, since a moved comment kept its place among the others; a targeted test pins
the place itself. Met in the roguelike (T-0138).

## Every example's library fetched with git; no submodules left (T-0077; 2026-12-01)

The seven submodules in `examples/vendor/` are gone, and `.gitmodules` with them: every
recipe names its repository, at the same commit the submodule had, so nothing an example
builds changed. raylib 6.0, Box2D 3.2.0 and miniaudio 0.11.25 by `version`; SDL by `rev`,
since its tags are spelled `release-3.4.18`, which no `version` resolves to; RGFW, sokol and
stb by `rev`, having no tag at the commit used. Each example has its own `dazzle.lock`. A
plain `git clone` now builds every example, and `dz examples show` prints one whole, so its
note that a copy needs `../vendor` went. CI no longer checks out submodules.

**A CMake build whose source moved is a new build tree.** Box2D and SDL failed on the first
build after the move: the checkout in the cache has the same files as the submodule, so the
content hash matched, and `dz` reconfigured the old tree in place, which CMake refuses ("does
not match the source … used to generate cache"). The source folder now goes into the
stamp's first line beside the build's own location, which removes the tree when it changes
(`build_cmake_libraries` in `crates/dz/src/native.rs`), and
`a_cmake_library_is_built_again_when_its_project_moves` moves a fixture's library to
another folder. Every existing CMake build is configured once more after this change.

## Generic instantiation against C++ templates, and the benchmarks' history (T-0075, T-0225; 2026-11-17)

**`tests/bench_programs/generics`** is the seventh whole-program pair: one generic driver
run for six key types, from `i64` to `Pair<String, u16>`, over an AVL tree map, a quicksort,
a binary search and a generic `Pair` with generic `Eq`, `Ord` and `Digest` impls, all the
program's own; the C++ half is the same code as templates rather than `std::map` and
`std::sort`, since the question is what Dazzle's monomorphization (§8.4, §8.6) costs, not
two libraries. At run time nothing (0.85× on clang++, 0.93× on g++). At build time from
clean, 1.3–1.4× the C++ half in release and 1.5× in debug: the C++ compiler compiles the
12,000 lines of instances Dazzle hands it where the C++ half is 375 lines of templates, and
Dazzle's own phases are 112 ms. After a one-line change Dazzle is ahead.

**Why the history is ratios.** `tools/bench_history.py` keeps every recorded run in
`tests/bench_programs/history.jsonl`, one line per program and compiler, and writes
`HISTORY.md` from it. A run is compared with the last one recorded on the same CPU and the
same compiler *version* (the first two runs, on clang 23 and GCC 16, are tables of their
own), ratio against ratio, never time against time: absolute times move 10–20% between
sittings and the halves of one run move together. The thresholds, 10% for run time and
20% for a build, are loose so that they catch a change of kind; the first compared run
moved by 0–1% everywhere but one build ratio (+4%). Recording is by hand, `--record` or
`bench_history.py record`, when a run is published: CI's shared runners are too noisy, and
recording there would make every run a commit. The history was backfilled from the 26
versions of `RESULTS.md` in git (216 records), so it starts on 2026-10-24, and its first use
was to date `json`'s g++ step from 1.05× to 1.00× to r137.

**T-0225 closed**: `json` measured again at 0.92× on clang++ and 1.01× on g++; what is left,
5–7 MiB of region chunks and a build that prices reflection on purpose, is not a gap in time.

**A codegen bug the pair found**: `&a < b` with `b` a `&T`, `T` a number, lowered to
`compare(addr(a), b)`; `native_trait_call` dropped a `&` on the right operand of a
primitive's `eq` and `cmp` but not on the left. It now drops both (`tests/run/generics`).

## Releases, the installers and `dz new` (T-0076; 2026-11-04)

The user asked what would make Dazzle easier to take up, and chose to start with being able to
install it: until now `dz` was built from source, with Rust, libclang and a `cargo build`
before a first program.

- **`.github/workflows/release.yml`** builds `dz` for x86-64 and ARM64 Linux (on Ubuntu
  22.04, so glibc 2.34 or newer will do), Apple-silicon macOS and x86-64 Windows. A tag
  `v0.1.N` publishes a release (the first, `v0.1.0`, on 2026-11-04); run by hand, it builds and tests the archives and keeps
  them as the run's artifacts, publishing nothing. `dz --version` names a release build by
  its tag (`DZ_RELEASE`); any other build is still `0.1.0`.
- **libclang** comes from LLVM's own release archives, pinned in `tools/release.py`
  (23.1.5). They build libclang with LLVM linked in statically, so on Linux it needs only
  libc, libstdc++, libgcc and zlib. The archives are 1–2 GB, so the script streams one and
  keeps only libclang and clang's 327 builtin headers (`stddef.h` and the rest, which glibc's
  headers include): about a minute. Stripped and gzipped, the x86-64 Linux release is 63 MB.
  `dz` already looked for libclang beside itself before anywhere else, and finds the headers by
  LLVM's layout rule, so no code changed for it: traced with `LD_DEBUG`, the archive's own
  copy is the one loaded.
- **macOS carries no libclang.** A Mac's C++ compiler comes from Xcode's command line tools,
  which ship libclang too, and clang-sys already looks there; it is the path CI tests. No
  Intel-Mac build: LLVM no longer publishes one to take libclang from.
- **Every archive is smoke-tested** before it is kept: unpacked, `LIBCLANG_PATH` unset, and a
  program built and run with it. `println!` reaches `std`, which imports `stdlib.h`, so the
  one program proves libclang loads and finds its headers.
- **`install/install.sh`** (`curl -fsSL https://dazzle-lang.github.io/install.sh | sh`) and
  **`install/install.ps1`** (`irm … | iex`) download the latest release, or the tag in
  `DAZZLE_VERSION`. They check it against `SHA256SUMS` and unpack it into `~/.dazzle`, then
  put its `bin/` on the PATH (the shell's startup file, or the user's PATH on Windows). They
  also say so when no C++ compiler is found. The site copies both to its root
  (`scripts/sync.mjs`). Tested here under `dash` against a local archive, twice: the second
  run replaces the first and adds no second PATH line.
- **The VS Code extension** is packed by the same workflow and attached as `dazzle.vsix`. It
  already ran the `dz` on PATH when it found none in the workspace.
- **`dz new <dir>`** (spec §17.3 listed it; T-0064 asked for it) writes a manifest, a
  `.gitignore` for `build/`, and `src/main.dz`: a function, a call of it, and a `#[test]` of
  it, so `dz run` and `dz test` both have something to show. It names the module after the folder (`-` read as `_`; `dz new .` uses the
  current one). It refuses a name that cannot be a module, and a folder that is not empty
  (`crates/dz/tests/new.rs`).

**The first dry run found that `dz` could not build anything on Xcode 15.** Linux, Windows
and the extension packed and passed, but macOS (GitHub's `macos-14` image, Xcode 15.4) failed
its smoke test: `module libc has no malloc`. A probe on a throwaway branch ruled out
libclang's choice: every combination failed, debug and release, command line tools' libclang
and Xcode's. Tracing the import showed why. Apple's libclang 15 reports an `extern "C" { … }`
block as an `UnexposedDecl` rather than a `LinkageSpec`, and the walk only looked inside the
latter, so every C function behind `__BEGIN_DECLS` was invisible: `malloc` and `free` for
`std`, and every function of a C library such as raylib. CI never saw it because its macOS job
runs on `macos-latest`, whose newer libclang reports a `LinkageSpec`. `flatten` in
`crates/dz_cppimport/src/clang.rs` now looks inside an `UnexposedDecl` too. The release job
builds on `macos-14`, so each release's smoke test covers the older libclang. Separately, on
macOS `dz` now loads the libclang beside the `clang` that `xcrun` picks, so the parser, the
SDK and the compiler are one toolchain.

Also: the README, the spec's examples and the site's pages write `String("ada")` rather
than `String::from("ada")`, which is the same constructor with a longer name. The user
looked at letting a literal convert where a `String` is wanted, and put it off (T-0170).

## What Dazzle's lead in the benchmarks is made of (2026-11-04)

The user asked whether `astar` beat C++ because its C++ half used `std::priority_queue`
rather than the same heap. Each C++ half uses its own standard library, so `astar` measured
Dazzle's SwissTable `HashMap` against `std::unordered_map`'s node per entry as well. To see
how much of each ratio the libraries make, Dazzle's map and its hashes, `List::sort_by`'s
introsort through a function pointer, and `astar`'s binary heap were ported line for line
into C++ and every C++ half run on them, with every pair still agreeing on its checksum.
Dazzle / C++, clang++ and g++: `astar` 1.00× and 1.01× (0.77× and 0.88× against `std`),
`expr` 1.19× and 1.13×, `words` 1.13× and 1.29×; peak memory `astar` 9.4 against 9.3 MiB,
`words` 37.6 against 34.0. The machine was busier than for the `std` run, every time
12–25% longer, so only the ratios compare. (The port had a bug of its own:
`values_[place(…)]` read `values_` before `place` grew the table, a use after free that
AddressSanitizer caught, and the kind Dazzle refuses to compile.)

The user then chose to keep `std` on the C++ side, as benchmarks between languages usually
do: each half uses its own library, and a report says where a library's choice decides a
ratio. `tests/bench_programs/README.md` and the website say that `astar`'s lead is mostly
the hash table, with these numbers; the port is not kept.

What placement is worth, from `tools/bench_regions.py`, each Dazzle half heap-only against
regions on the same day: `astar` the same, `expr` 3–7% slower heap-only, `words` 30% slower
heap-only on clang++ but 5% faster on g++ (T-0165).

## `HashMap` is a SwissTable (T-0164; 2026-11-04)

Library work; no program behaves differently, and §14.2's description of the map is
updated. The user chose a SwissTable over Robin Hood probing, the smaller change, once it
was the faster and smaller of the two.

- **The layout** (`std/collections/hash_map.dz`): one control byte per slot, `0xFF` for
  empty, `0x80` for a removed entry's marker, or seven bits of the hash. The bits are taken
  from the top of the hash times a large odd constant, so a weak hash still spreads them.
  The first group's eight bytes are repeated after the last slot, so a group read from any
  slot stays in the array. Keys and values are in their own arrays, as before. The table
  doubles at seven eighths full: `m_growth_left` counts the empty slots that may still be
  filled.
- **A lookup** reads eight control bytes as one word and matches the tag in all of them at
  once with integer arithmetic, since std has no SIMD. The first match's byte comes from a
  multiply, since Dazzle has no count-trailing-zeros. It compares keys only at matches and
  stops at a group holding an empty slot. Probing steps by growing multiples of a group,
  which visits every group of a power-of-two table.
- **Removal** marks the slot empty again when fewer than a group's worth of full slots
  surround it, so no probe can have passed it; otherwise it leaves a marker. When markers
  take the last room, the map is rebuilt at the same size if at most half of it holds
  entries, and doubles otherwise, so a map whose keys churn does not grow without bound.
  A rebuild hashes every key again, since a slot keeps only seven bits.
- **The group is loaded with a `memcpy`.** Assembled byte by byte, clang++ made it one load
  and g++ eight; that alone cost g++ most of `astar`'s gain. Byte order is checked by a test
  both compilers fold away, with a swap for a big-endian target.

Measured against the previous map, the same programs' C++ built by each, eleven alternating
runs at a load average of about 2:

| Program | clang++ | g++ | Peak memory |
|---|---|---|---|
| `astar` | 371 → 321 ms | 410 → 354 ms | 17.4 → 11.2 MiB (the C++ half: 12.6) |
| `expr` | 164 → 160 ms | 165 → 159 ms | about the same |
| `words` | 144 → 143 ms | 165 → 174 ms | 37.3 → 36.6 MiB |

`words` on g++ is the one loss. Its lookups go through `get_mut_str`, which compares keys
through a function pointer, and a 7-bit tag lets through more false matches than the
32-bit hash the old map stored. `RESULTS.md` is not re-measured: the machine was running
other work, and a run at a load average of 17 to 32 put the C++ half of `astar` at 2.5
seconds.

**Found on the way: the formatter broke a chained comparison.** It dropped the parentheses in
`(i % 2 == 0) == found`, and `a == b == c` does not parse, since comparison does not chain
(§11.1). A comparison inside a comparison now keeps them (`dz_fmt`, the `Binary` arm), and
`tests/fmt/expressions.dz` has both sides.

Tests: `tests/run/hash_map_churn` covers:
- half the entries removed and added back;
- a window of 100 keys slid along 100,000 times, whose slot count must stay small;
- 300 keys under one hash;
- `retain`, `clear`, a copy, `get_or_insert` counting, and `String` keys removed by `str`.

It is clean under ASan and UBSan with regions on and off. Every run program prints what it
did, every benchmark the C++ half's checksum, and the sanitizer suite is clean.

## A smaller `Box` moved once, and a smaller map slot (T-0097, T-0164; 2026-11-04)

Compiler and library work; no program behaves differently.

- **`Box` is 24 bytes, from 40** (`std/memory/box.dz`). It kept the size, alignment and
  drop function of what it was made as, so a `Box<UiElement>` holding a `Button` could drop
  and free a whole `Button` through any allocator. One function made for that type,
  `drop_boxed_as<T>`, now does both, so the box keeps only the pointer, its allocator and
  that function. `dz_cpp`'s upcast constructor copies three fields where it copied five.
- **A constructor's parameter that it always moves out takes its argument by reference**
  (`consumed_params` in `dz_cpp/src/lib.rs`). It qualifies when it owns memory and cannot
  be copied, is named once, by a `move` that every path reaches before any `return`.
  `Box(value: T)` moved its value three times (into the parameter, into the body's binding,
  into the allocation) and now moves it once. Only constructors: a function value or a
  trait method fixes its C++ signature. Measured by hand-edited C++ first: 5% on `expr`
  with clang++, 1.5% with g++.
- **Not done: building a union literal directly in its variant.** A constructor per
  variant, from its payload, measured within noise against the default, `become` and
  field-by-field assignment the literal does now: the C++ compilers already see through it.
- **A `HashMap` slot keeps a 32-bit hash, from 64** (`key_hash` folds the halves). It picks
  the home slot, tells empty from full and skips most key comparisons, and 32 bits do all
  three, so a slot is 4 bytes smaller.

**T-0164, measured.** Its guess, that a region keeps a growing map's old arrays, was wrong:
`tools/bench_regions.py` gives `astar` the same peak on the heap as in regions (19.3 and
19.4 MiB), and `words` a higher one on the heap (44 against 41). Instrumenting `astar` found
the cause in `HashMap`'s layout. Its largest search holds 110,069 entries in each map, and
both maps grow to 262,144 slots, 42% full, since a map doubles past three quarters. While
`came_from` grows, its old arrays are alive beside the new ones. With 20- and 24-byte slots
that came to about 14.6 MB of the 19.4 MiB peak, the runtime's baseline being 3.5. The
32-bit hash brings `astar` to 17.4 MiB and `words` to 40. What is left is the open-
addressing layout itself, and for `words` likely each short `String`'s own allocation,
which `std::string` keeps inline (T-0156); both are left in T-0164.

Against the C++ half, `bench_programs.py`, nine runs (`RESULTS.md`): `expr` 1.17× on
clang++ and 1.10× on g++, from 1.33× and 1.20× after T-0146; `astar` 0.81× and 0.95×;
`words` 0.78× and 0.87×. The machine was loaded, so the ratio within the run is the figure.

Tests: the crates' tests; the run suite on clang++ and g++ (all but `every_example_builds`,
whose graphical examples need X11, GL and ALSA headers this machine lacks); every run
program under ASan and UBSan. The HIR snapshot of `std` changed only in the hash's type.

## `sort_by` an introsort, and `String::push` inlined (T-0096; 2026-11-04)

Library work, no language change. `List::sort_by` was a heapsort, chosen for allocating
nothing and having no bad inputs, but it makes about twice quicksort's comparisons and
jumps around memory: about 100 ms of `words`, against 19 ms for `std::sort`. It is now an
introsort, as `std::sort` is: quicksort around a median of three, insertion sort at 16
elements or fewer, and the heapsort kept as the fallback once quicksort has gone
2·log2(n) splits deep, so the old guarantee holds. About 20 ms now. `exchange` is `swap`
without its checks, and returns at once for one index, since moving out of a slot and back
into it would read the slot after emptying it. `tests/run/sorting` gained larger inputs, and
gave the same output with the sort forced down each path alone.

A profile then had `String::push` called 14 million times on clang++, its path past ASCII
making it too large to inline; that path is `push_encoded` now. `bench_programs.py`, nine
alternating runs, Dazzle / C++: `words` 0.77× on clang++ and 0.97× on g++; `astar` 0.92× and
1.08×; `expr` 1.47× and 1.22×. Between runs on this machine a ratio moves by about a tenth.

## A one-word allocator handle (r132; D-0103; T-0228; 2026-11-14)

The user chose, of the three ways T-0228 laid out, to make every `^mut Allocator` one word,
not only the containers' field. Each implementation of `Allocator` keeps its vtable as a
hidden first member, `_dz_vt`, and `Allocator__dyn` is `ThinDyn`, the address alone, which
reads the vtable from the object. `std`'s source did not change: `String`, `List`,
`HashMap`, `Deque`, `Box` and `RcBlock` still hold a `^mut Allocator`, and every placed call
still passes one, each now a word.

- **The vtable is a `constexpr` variable**, `Heap__Allocator__vt`, and `dz_vtable` for a
  thin trait a `constexpr` function returning its address, declared before the struct so the
  member's default can name it. Statics are now emitted after the vtables: with the function
  defined above it, `inline Heap HEAP = Heap{}` is constant-initialised, as it was with no
  member to set, instead of falling to dynamic initialisation in whatever order C++ starts a
  program's statics, which a static built from the heap could have run before.
- **The handle is made from `&p->_dz_vt`**, not `p`, so through a derived type it is still
  the implementation's own address, and a type that implements no `Allocator` has no such
  member and does not compile.
- **The region's direct call (T-0151) compares `vt()`**, the allocator's first word, which
  the call touches next anyway.
- **`DZ0587`**: only a struct of the implementation's own module, not generic, with no base
  and no `virtual` method, may implement `Allocator`; an imported header's struct is
  refused too. Nothing in the repository implemented it otherwise.

Measured on every benchmark, the run before and after on the same machine in one sitting
(`RESULTS.md` is the after):

| Program | Compiler | Before | After | Peak memory before → after |
|---|---|---:|---:|---:|
| json | clang++ | 259 ms (1.15×) | 239 ms (1.07×) | 235.9 → 208.3 MiB |
| json | g++ | 278 ms (1.32×) | 262 ms (1.24×) | 234.0 → 209.9 MiB |
| words | clang++ | 139 ms (0.90×) | 136 ms (0.88×) | 37.8 → 33.5 MiB |
| words | g++ | 146 ms (0.88×) | 148 ms (0.89×) | 38.0 → 34.0 MiB |
| astar, expr, raytrace | both | | within 2 ms | unchanged |

`json`'s types are now the size of its C++ half's, `String` and `List` 32 bytes, `Json` 40
and a member 72 (`sizeof` in the generated C++), so the 27 MiB it still holds more is not
their size; T-0225 has the other suspect, what a region keeps of a list that grew, not yet
measured on its own.

## Moves that leave nothing to reset, and small `std` functions inlined (T-0225; 2026-11-14)

Compiler and library work, no language change. On `json`, from 1.25× its C++ half on
clang++ to 1.16×, and 1.42× to 1.31× on g++:

- **`move(x)` of a copyable local is a plain C++ move** when the reset §6.4 promises cannot
  be seen. The flow analysis refuses any use of a moved-from local and ties any reference or
  pointer to it, so only its drop meets it again, and the C++ move leaves a value harmless to
  destroy. `take` had built a default and assigned it: for a union, a switch and a drop on
  every `push(move(v))`. Guarded by `drops_silently` (no `drop` of the program's own
  anywhere in the value, which could print, and no base) and by the function making no
  pointer with an explicit cast, which ties do not follow. Parse 138 → 123 ms.
- **`let v = f() or return` names the value in the result** it was read out of, a
  temporary of the same block declared just before `v`, rather than moving it out: one move
  of a union fewer per element. Also only where `drops_silently`, since otherwise the
  moved-from value left behind would no longer be dropped. Parse 125 → 120 ms.
- **`let _ = move(x)` drops `x` there.** It was emitted as `(void)(mv(x))`, a cast that moves
  nothing, so a move-only `x` lived to the end of its scope; it now builds the value and
  lets it go. `tests/run/discarded_move`, which the old compiler got wrong.
- **`cut_bytes` inline**, its panic moved to `cut_bytes_failed`; `slice_bytes` and
  `is_utf8_boundary` `#[inline]`; `Formatter::write_char`'s non-ASCII path a call of its own
  so the ASCII one inlines; `String`'s `drop` `#[inline]`. About 10 ms together.

Tried and not kept: returning `f()`'s result whole from `return f() or return`, which C++'s
own elision had already covered. One cost, kept knowingly: `words` on g++ went from 141 to
148 ms (0.85× its C++ half to 0.89×). The plain moves shrank `std`'s `HashMap` and `List`
code enough that g++ now inlines the map's lookup, `get_mut_str`, into `words`'s loop, and
the loop is slower for it; nothing does more work, and clang++ did not move. What is left of `json`'s gap is mostly memory, its
containers' two-word allocator handle (T-0228, a design question).

## Floats written in full, and `loop` (r130, r131; D-0101, D-0102; 2026-11-14)

Two language changes the `json` benchmark led to, both the user's choice.

**`{}` on a float** (r130, D-0101, T-0223) writes the shortest digits that read back to the
value, in plain decimal, as Rust's `{}` does; it was `snprintf("%g")`, six significant
digits. The runtime's `format_float` gets the digits from `std::to_chars`'s scientific form
and lays them out itself: its fixed form writes a large whole number's exact digits
(`f64::MAX` as 309 of them), where Rust and D-0101 write the shortest digits and zeros, and
the standard breaks that tie the other way. Where the C++ library has no floating
`to_chars` (libc++ before it had `from_chars` too, as on macOS), `%.*e` at one more digit
each time until `strtod` reads it back gives the same digits; `DZ_FLOAT_FALLBACK` forces
that path, and `float_text_is_the_same_without_to_chars` holds it to
`tests/run/float_text`'s expected output. Checked beyond the corpus: the two paths agreed
on 200,000 random `f64` and `f32` bit patterns, and every `f64` matched Python's `repr`.
`Format for f32` passes the `f32` rather than widening it, `std`'s buffer is 336 bytes (an
`f64` in plain decimal can need 327), and `error(...)`'s messages format floats the same way.
`tests/run/formatting` and `math` print more digits, and so does one test in `run.rs`, where
an `f32` that is 1.9999999 had been rounded to `2`. `json` went from 1.40× its C++ half
to 1.25× on clang++, and from 1.56× to 1.42× on g++.

**`loop { … }`** (r131, D-0102, T-0224). The parser makes it a `while` whose condition is a
`true` spanning the keyword, with `is_loop` for the formatter and the dumps, so every walker
of a `while` walks it unchanged. The checker marks each loop a `break` leaves, labelled or
not (`LoopFrame::left`), and a `loop` none leaves is `forever` in the HIR, which definite
return treats as never falling through. `tests/flow/loop_never_ends.dz` and
`loop_left_by_break.dz` are the pair; `tests/run/looping` runs it; the lexer, parser and
formatter corpora have it, and the language server's keywords and the VS Code grammar know
it. Left for later: the warning on `while true` that suggests `loop` (T-0226, 0.3), and a
move on a path that ends in `return` counted when a loop body runs again (T-0227).

## A JSON reader and writer against C++ (T-0173; 2026-11-14)

A benchmark, with a compiler fix and two library changes it found; no language change.
`tests/bench_programs/json` generates 100,000 records as a JSON document, parses it into a
recursive union of `String`s and `List`s, turns the tree into a `List<Record>` by hand (a
`String` cannot be built at a raw address in safe code, so reflection does not read), and
writes the records back through a serializer written once against reflection's type table.
The C++ half has a `std::variant` tree and hand-written `from_json` and `to_json`. Both
agree on every byte written; its numbers have at most six digits, since `{}` on a float is
`%g` (T-0223).

- **The checker overflowed its stack** on a union holding a `List` of itself: `copyable`
  asked about `List<Json>`, whose `impl<T: Copy> Copy` asked about `Json` through
  `impl_applies` and `implements`, from an empty stack each time. The stack is now kept in
  a thread-local while an `impl Copy`'s bounds are checked, so the cycle is seen and
  answered as `copyable_guarded` answers cycles. `tests/run/recursive_union`.
- **`List`'s first allocation** was 8 elements whatever their size; it is now 8 bytes, 4
  elements up to a KiB, 1 beyond, as Rust's `Vec` does. `json` 376 → 329 ms and 316 → 237
  MiB; the other programs unchanged.
- **`parse_f64`** goes through `std::from_chars` where the C++ library has it for floats,
  falling back to `strtod` for anything it does not take, so no result changes. The parse
  160 → 142 ms.

Tried and not kept, since neither measured: `List::push` marked `#[inline]`, and
`Formatter::write_char`'s encoding moved out of its inline body. `json` is 1.40× its C++
half on clang++ and 1.56× on g++, from 1.70× and 1.91×; T-0225 has the profile of the rest,
most of it float text and a union moved through every `!->` return.

## A literal on the left takes the right's type, and a union's `switch` ends in `else` (T-0222; 2026-11-14)

Compiler work, no language change. With `perf` allowed, `raytrace`'s remaining 10% was
profiled, and then bounded: the generated `intersect`, `closest`, `sky` and `trace`
rewritten by hand as clean C++ on Dazzle's own types and operations ran 475 / 625 ms
(clang++ / g++) against 501 / 688 generated and 455 / 624 for the C++ half. So most of the
gap was the shape of the generated code, not the types, and T-0222 records which shapes
were tried one at a time; most interact, and two changes are clear:

- **A number on the left of an operator** stayed untyped while the operator became the
  right operand's type, then settled on `f64`: `0.5 * x` for an `f32` `x` reached C++ as
  `0.5 * x`, computed in `double` and narrowed, against spec §2.5. The checker now checks
  the right operand first when the left is a written-out number (`literal_on_left`, decided
  from the syntax so a long sum is not checked twice per level), for arithmetic, bitwise
  operators and comparisons, and lends its type only when it is a number. `std`'s
  `Random::unit_vec3` took its square root in `double` because of it; `hir_typed` shows 13
  literals retyped, all the right way. `tests/run/literal_left` pins it with values that
  round differently the two ways.
- **A union's `switch` with no `default` ends in `else`**: the checker proved the arms
  exhaustive and only building a union sets its tag, so testing the last variant gave the
  C++ compiler a branch that cannot be taken. Not an enum's, which C can give a value no
  variant names. `a_union_switch_ends_in_else` pins both. `raytrace` 498 → 486 ms on
  clang++ and 688 → 668 on g++.

`raytrace` is now 1.07× its C++ half on both compilers, from 1.10×; the other programs did
not move beyond their noise.

## A module's private functions are `static` (T-0221; 2026-11-14)

Compiler work, no language change. Every free function was declared in its module's header,
so had external linkage, `pub` or not. clang++ inlines a function with one caller when it
has internal linkage, as a C++ one in an anonymous namespace does, and otherwise judges it
by size alone; LTO did not make up for it. Now a free function only its module's `.cpp` can
call is declared at the top of that `.cpp` and defined there `[[maybe_unused]] static`.
`Emitter::file_local_fns` decides it from the module's own code alone, since an incremental
build re-emits only the modules an edit can reach (T-0197): not `pub`, generic, `extern`,
`#[inline]` or attributed, not `main`, and named only by bodies emitted into that `.cpp`,
which leaves out generics' bodies (instantiated where used), field defaults and `#[inline]`
bodies (in the header), default arguments (written at each call), and constants and
statics. A module declaring a macro is left alone, since an expansion elsewhere might name
one of its functions, and so is `std`, whose C++ every program shares. Methods cannot be
covered: a member of a class declared in the header has the class's linkage.

`raytrace` went from 1.25× its C++ half on clang++ to 1.10× (565 ms to 500, C++ 454); g++
was unmoved at 1.10×, since it keeps `intersect` out of line in both halves, and the other
three programs moved within their noise. One test searched the `.cpp` for `void grow(` and
now found the declaration first; it looks for the definition. What is left of the gap is
T-0222, where four more experiments are recorded, none of which explained it.

## A ray tracer against C++ (T-0174; 2026-11-14)

A benchmark, no language change. `tests/bench_programs/raytrace` is the tracer of
`examples/stb` without the PNG, twice: the Dazzle half on `std::math`'s `Vec3`, the C++ half
on a `Vec3` struct with operators, `std::variant` and `std::optional`. Its SplitMix64 replaces
`std`'s `Random`, and the checksum is over the image's bytes. The first program here that is
mostly floating point, and the first where both halves must compute the same floats: they
agree on every byte, with each expression written in the same order on both sides and both
built with `-ffp-contract=off`. That flag comes from the program's new `cxx_flags.txt`, which
`tools/bench_programs.py` and `whole_program_benchmarks_agree_with_their_cpp_halves` give both
halves, the Dazzle one through `DZ_CXXFLAGS`. The script also builds a Dazzle half once
uncounted before timing clean builds, so a program's own flags do not time a `std` compile.

It is 1.25× its C++ half on clang++ and 1.11× on g++. `perf` was not allowed on the machine,
so the gap was found by editing the generated C++, or the C++ half towards it, and timing
each. A switch case copying its payload, `Material` and all, cost 22 ms; that is the
language's rule (D-0043), so the benchmark borrows with `case Sphere(&s)`, as the C++ half's
`get_if` does. Most of the rest on clang++ is `intersect` not being inlined: the C++ half's
functions are in an anonymous namespace, and Dazzle's private ones have external linkage,
which LTO did not make up for (`static` in the generated code, 575 ms to 531). An empty
`Opt<Hit>` building a whole `Hit` costs g++ about 27 ms. Both are T-0221.

## A tree of `Box`es in a region skips its drop (T-0218; 2026-11-14)

Compiler work, no language change. `expr` put each statement's tree in the region of its
pass but dropped it node by node anyway: a union of `Box`es was never releasable, a type
reaching itself was answered "no" while being worked out, the parser's mutually recursive
functions never counted as building their results whole (a least fixpoint), and the tree
arrived through a tuple `let` with `or`, which was not followed. Now the memo and
`whole_functions` take the largest answer, unions and `Box`es of releasable types are
releasable, one walk (`Whole`) follows sites, literals, `or` and locals grown from
themselves, and a `Box(…)` is whole only when what it holds is. A value holding a union or a
`Box` skips its drop only in a local that is not `mut`. `expr` went from 1.10× its C++ half
to 1.05× on clang++ and 0.96× to 0.92× on g++; the rest of the gap is moved-from
destructors (T-0097).

## `Formatter` appends in place, and decimal digits divide by a constant (T-0217; 2026-11-14)

Library work, no language change. Timing `expr`'s phases against its C++ half showed its
generator at 41 ms against 29–31, the rest close. `Formatter::write_str` was one
out-of-line call per piece, `write_char` went through it with a 4-byte buffer, and
`write_digits` divided by a parameter, two hardware divisions a digit. `write_str` is now an
`#[inline]` append to the `String` when nothing else is asked for, `write_char` pushes an
ASCII byte, and base 10 has its own loop. The generator went to 33 ms on both compilers;
`expr` to 1.10× its C++ half on clang++ and 0.96× on g++, from 1.15× and 1.03×. The same
timing found what is most of the rest: each statement's tree is dropped node by node
although its region frees it (T-0218), worth 13 ms of the 72-ms parse-and-evaluate loop.

## A `for` range's end is evaluated once (T-0216, r128, D-0099; 2026-11-14)

A language change, the user's choice. `for i in a..b` was emitted as a C++ counting loop
whose condition re-evaluated `b` before every pass; now `a` and `b` are evaluated once,
before the first, as Rust's `for` does, the end held in a variable declared with the
counter. A literal or constant end is still written in place.

## A loop that kills nothing indexes its `List`s through a slice (T-0215; 2026-11-14)

Compiler work, no language change. After T-0214, writing through a `&mut List` in a loop was
still 7× a slice on clang++: after each store C++ could not prove the list's length and
array unchanged. The tie analysis can, so `dz_flow::views` picks, per loop, the lists it
indexes that nothing inside it may kill, and codegen builds a slice of each before the loop
and indexes that, every index still checked. `dst[i] = src[i] * 3` went from 41 µs to 6 µs
per 100 000 elements on clang++; g++, which vectorizes neither, is unchanged. A failing
index now panics as a slice's does, at the user's line. On the way: g++ stores a bounds
check's `SourceLocation` on every pass, and `for i in a..b` evaluates `b` on every pass,
which the spec does not settle; T-0215 records both.

## `#[inline]` reaches another module's generics, and `List` loops vectorize (T-0214; 2026-11-14)

Compiler and library work, no language change. The question was whether bounds checks cost
in loops; they do not. On clang++, a sum over a `List<i32>` took 22.7 µs per 100 000
elements indexed and 20.3 µs with `for &x`, against 2.6 µs over a slice whether checked or
`unsafe`. The emitter collected `#[inline]` from the module being emitted only, so `std`'s
never reached a `List<i32>` the program instantiates (T-0185 puts instance bodies in the
program's `.inst.cpp`), and link-time inlining came too late for the vectorizer. Now the set
is every module's; `List`'s accessors and the slice iterators are `#[inline]`; and a
constructor that only stores its parameters goes in the header, since `SliceIter`'s, out
of line, kept the iterator in memory. Both `List` loops now run at 2.6–3.2 µs. g++ 14
vectorizes none of them and did not change. The whole-program benchmarks did not move, none
walking a `List` in order in its hot path. Writing through `&mut List` in a loop is still 5×
slices on clang++; T-0214 says why and what would fix it.

## `List`'s index checks inlined (T-0157; 2026-11-04)

Library work, no language change. A gprof profile of `astar`'s release build showed that
link-time optimisation already inlined `Hash` and `Ord`, but not `List::index_mut` (100
million calls, 15%) or `List::swap` (32 million, 5%), called from the binary heap's sift
loops. Each formatted its out-of-bounds panic in its own body, so a one-compare accessor
was too large to inline. The panics moved into `list_index_out_of_bounds` and
`list_swap_out_of_bounds`, and the three accessors now inline. `bench_programs.py`, nine
alternating runs, Dazzle / C++: `astar` 0.84× on clang++ and 0.95× on g++, faster than its
C++ half for the first time; `words` 1.11× and 1.07×; `expr` 1.40× and 1.27×. The machine
was as noisy as the day before. `HashMap`'s regrowth was left: the C++ half regrows too, and
it is now about 2% of `astar`. Peak memory, 50% over C++ in `astar`, is T-0164.

## Fewer moves through `or return`, and a union's move without a reset (T-0097; 2026-11-04)

Compiler work, no language change. A gprof profile of `expr` had `Expr::become`, a union's
reset, at 27 million calls for 1.6 million tree nodes: each level of the recursive parser
moved its `Expr` four times, and every move reset its source.

- **`or` read in place** (`or_in_place` in `dz_cpp`): `x or return`, and any `or` whose
  clause is `return`, `break`, `continue`, a panic or `unreachable`, no longer builds a
  default value for the clause to fill. The value is moved straight out of the `Res` or
  `Opt`. `tests/run/optionals` prints two fewer `drop 0`s, the drops of those defaults.
- **`Res` by reference**: its constructor and `good` took the value by value, one move more
  per `return`.
- **A union's move leaves its source's variant** (`union_decl`): the payload's fields are
  each moved from, and so at their own defaults, and a union has no `drop` of its own
  (§7.5), so dropping the source later drops only defaults. A source a program can still
  reach is reset as §6.4 says, by `take` rather than a plain move (`moved_out`): a field, an
  element, anything through a pointer, a static, and the optional `or` and `if let`
  consume. A local is never read after its move (`DZ0401`), and a temporary never at all.
  `tests/run/unions` gained a union moved out of a field and out of a struct moved whole,
  each sound dropped once.

`become` fell to 14.7 million calls with the first two. Measured Dazzle against itself
(the generated C++ with and without the reset, eleven alternating runs), the third is 11%
on clang++ and 1% on g++. Against the C++ half, `bench_programs.py`, before and after all
three: `expr` 2.10× → 1.50× on clang++ and 1.66× → 1.31× on g++. The machine was noisy, the
C++ half itself ranging from 134 to 181 ms between runs, so the ratio within one run is the
figure to read.

What is left of T-0097: `Box(value: T)` moves its value twice, `Box` is 40 bytes (a
library decision), and a union literal is built as a default, then switched to its variant,
then filled field by field. A region for each statement's tree (T-0146) measured 5–7% on
`expr` by hand-edited C++.

## Inlining across modules: `#[inline]` (r106, T-0153) and LTO (T-0154; 2026-11-03)

A `gprof` profile of the three benchmarks, regions on, found allocation a small cost and
missed inlining a large one: each module is its own translation unit, so `std`'s small
functions were calls from the program however often they ran (`String::push` 14 million
times in `words`, `hash_combine` 11 million in `astar`), and `Allocators::Global()` ran 32
million times in `words`, the default a move resets a `String`'s allocator to. Two fixes,
each for what the other misses:

- **`#[inline]`** (spec §12.8, r106), described but refused until now: the body goes in the
  module's header, after everything else in it, and every caller can inline it. An
  associated constant's function always goes there. `std` marks `String`'s small methods,
  `hash_combine`, `string_is`, the text iterators' steps and `write_char`.
- **`-flto=auto`** on Dazzle's code in `--release` and `--shipping`, with one retry without
  it, and a note, when a toolchain cannot link it.

Measured against the compiler before both, fastest of twenty alternating runs: clang++
`astar` and `words` 18% faster and `expr` 8%; g++ `words` 13%, `astar` and `expr` 4–5%.
On g++ `#[inline]` gives most of it; on clang++, LTO. Debug builds (`-O0`) are unchanged.

## A build compiles only the C++ it emitted (T-0087; 2026-10-26)

`compile` used to pass every `.cpp` in `build/cpp/` to the C++ compiler. So a module that
had been renamed or removed left a stale `.cpp` behind, and that file failed with `DZ0803`
against a runtime it was not generated for. The error named source that no longer existed.
`examples/ownership` hit this after its `books` module went.

`BuildOutput` now carries `files`, every file `emit_cpp` emitted whether or not it was
rewritten, and `compile` takes its sources from that list. Nothing in the folder is deleted,
since a user may have put something there. `a_build_ignores_cpp_left_behind_by_a_module_that_is_gone`
plants a `.cpp` holding an `#error`, builds `hello`, and checks that the build succeeds and
the file is still there. Without the fix, the test fails with the original `DZ0803`.

## `--timings`, and where a build's time goes (2026-10-25)

The user asked for the benchmarks to show compile times, broken down by phase. Nothing in
`dz` measured a phase, so `check`, `cpp`, `build` and `run` now take `--timings`, which
prints each phase and its time on standard error once the command is done (spec §17.3).

- `dz_driver::Timings` is a list of named durations, filled by `analyse_prepared`:
  manifests, C and C++ headers, CMake builds (only when there was one), lex and parse, `#if`
  and macros, resolve names, type check, ownership, and instantiate generics. `dz` adds
  emit C++, C and C++ libraries, and the C++ compiler. Nothing reads a duration back, so
  every phase is still a pure function of its input (invariant 3).
- Header import and CMake happen inside `dz_project::load_for`, which cannot depend on the
  driver, so the workspace carries `LoadTimes`, and the driver subtracts them from loading.
- A test (`timings_name_every_phase_on_standard_error`) pins the phase names, since
  `tools/bench_programs.py` reads them. The runner now builds each half three times from
  clean, takes the medians, and reports Dazzle's own phases, the header import and the C++
  compiler separately.

**What it showed**, on the three benchmark programs at `-O2` with g++ 16: Dazzle's own
phases take about 35 ms, and importing `stdlib.h` with libclang takes about 380 ms. The
standard library imports it for `Allocators::Global`, so every program pays that. The C++
compiler on the generated code takes about 1.4–2.4 s, against 0.3–0.5 s for the same
program written in C++, because the standard library's C++ is compiled again every time.
Both are filed: T-0101 (cache imported headers) and T-0102 (stop recompiling the standard
library).

## Whole-program benchmarks against C++ (T-0090; 2026-10-24)

`tests/bench` compares one construct at a time. The website wanted a number for a whole
program, so `tests/bench_programs` has three, each written idiomatically twice: `astar` (A*
over a grid with a generic heap and struct-keyed maps), `expr` (generate, tokenize, parse into
`Box`ed unions, evaluate, with errors through `!->`) and `words` (a word count over generated
text, then a sort). `tests/bench_programs/README.md` has the rules.

- **Same compiler, same flags, same result.** For each compiler, the Dazzle half is `dz build
  --release --cxx X`, and the C++ half is `X -std=c++17 -O2 -fno-exceptions -fno-rtti`.
  Dazzle's code also gets `-fwrapv`, the cost of its wrapping arithmetic, which the C++ does
  not get. Input comes from SplitMix64, written out on both sides. Every program prints a
  checksum over its whole result, and any order that could tie is made total, since the two
  sides' heaps and sorts are different algorithms.
- **`tools/bench_programs.py`** builds from clean, times `dz cpp` separately as the front end,
  runs the halves alternately, takes the median of ten, and refuses to report a pair whose
  checksums differ. It writes Markdown (`RESULTS.md`) and JSON, with the CPU, the compilers'
  versions, the commit and the load average before and after. Runs go through
  `measure.cpp`, a fork/exec/`wait4` helper, because a process started from Python reports
  the interpreter's ~18 MiB as its own peak until it calls exec.
- **A test**, `whole_program_benchmarks_agree_with_their_cpp_halves`, builds every pair at
  `-O0`/`-O1` on the input in `quick_args.txt` and requires the same checksum.

**The temporary arena.** The Dazzle halves first allocated everything from the global heap.
The user pointed out that a Dazzle program would put scratch memory in `Allocators::Temp`,
so each program was measured both ways, interleaved in one sitting. `expr`, with each
statement's tree in the arena and a reset before the next, was 5–11% faster. `words`, with
the whole count in it, was 6–7% faster, but peaked at 71 MiB instead of 44, because what a
growing text or table leaves behind is not reused. `astar`, with each search's heap and
maps in it and a reset after the search, was 4–5% *slower* and 30% larger. Its maps grow
past the arena's 64 KiB chunk, so every resize became a `malloc` of its own (T-0099). It stays on the
global heap, with a comment saying why. The C++ halves use the default allocator;
`std::pmr::monotonic_buffer_resource` would be the matching strategy, and is not used.

**The published run:** Dazzle at 1.3–1.45× C++ with g++ and 1.55–2.1× with clang. Build time
is 1.8–3 s against 0.3–0.5 s, of which the front end is about 0.5 s. Phase timings, taken with
`Instant` in throwaway copies, located most of the gap. Neither `perf` nor valgrind works
on this machine; valgrind cannot decode its glibc's AVX-512.

- `words`: `List::sort_by` takes 100 ms where `std::sort` takes 19 (T-0096).
- `expr`: parsing takes 120 ms where C++ parses and evaluates in about 80. Each `!->` step
  moves a union twice through a default-constructed temporary (T-0097).
- `astar`: not broken down yet.

**Three codegen bugs the programs found, fixed** (each with a case in `tests/run`):

- A `const` array built from casts, `const OPS: [2]u8 = ['+' as u8, '-' as u8]`, failed to
  compile. The C++ is `constexpr`, and `dz::cast` was not. It is now (`tests/run/statics`).
- `let (name, tree) = parser.statement() or { … }` copied each element out of the tuple
  temporary, and `Expr` is move-only, so the C++ did not compile. An element that owns
  anything is now moved out (`tests/run/failure`).
- `let tokens = tokenize(text) or { … }` **copied the whole list twice**: out of the result,
  then into `tokens`. `List<Token>` is copyable because `Token` is, and both lowerings moved
  only what could not be copied. Both sources are compiler temporaries that are never read
  again, so anything that owns something is now moved out of them (`copy_is_free` in
  `dz_cpp`). `expr`'s peak memory went from 298 MiB to 140, below C++'s 151, and its g++ time
  fell from 402 ms to 310.

Writing them also turned up some friction, not filed as tasks: `while true { … return }`
does not count as returning on every path (DZ0405); a moved-out local must be returned as
`move(x)` rather than `x`; and `if let (a, b) = opt` does not parse. A `str` cannot be cut
safely at all, which is T-0098.

## `--no-line-directives`, and `dz` as WebAssembly for the website's playground (2026-10-24)

The website gained a playground: Dazzle on one side, the C++ it compiles to on the other,
regenerated as you type. It needed two things from the compiler.

- **`--no-line-directives`**, which spec §16.3 had promised and nothing implemented. `dz
  run`, `build`, `cpp`, `test` and `bench` take it; `dz_cpp::emit` now takes an `Options`
  (the `Mode` plus `line_directives`). Every place a directive would go is still tracked, so
  the output is the default output with its `#line`s removed and nothing else — a test
  (`no_line_directives_leaves_out_the_directives_and_nothing_else`) holds every generated
  file, `std`'s included, to exactly that. `#location` and panic locations are unaffected:
  they are rendered from spans, never from C++'s `__LINE__`. Without directives nothing
  names the copies of the standard library's sources written beside the C++, so they are
  not written.
- **`dz` builds for `wasm32-wasip1`.** The browser runs the real CLI over an in-memory
  filesystem (a WASI shim), so the manifest, the analysis and the emitter are exactly
  `dz cpp`'s. Two things stood in the way. libclang cannot be loaded in WebAssembly, so the
  libclang half of `dz_cppimport` moved to `clang.rs`, built only off-wasm, and `clang-sys`
  became a target-specific dependency. But `std` itself imports `stdlib.h` for
  `Allocators::Global` (spec §14.2), so a WebAssembly build carries that one header in
  `builtin.rs`: `malloc` and `free`, the declarations `std` calls, under a pseudo-path whose
  text `dz_cppimport::read_file` serves. The generated C++ is the same either way, since it
  includes the real `<stdlib.h>`. Any other `import cpp` reports that this build has no
  libclang. A test holds the carried declarations to what libclang reads from the real
  header, parameter names aside (`__size`, `_Size`), so the two cannot drift. The other
  obstacle was `std::env::temp_dir()`, which panics on WASI; `dz_project` used it only as
  the directory `std`'s header is imported from, which the carried header never reads.
- CI builds `dz` for `wasm32-wasip1` on Linux, so a dependency that cannot target it fails
  there rather than in the website's deploy.

Under Node's WASI on Windows, a glob in `sources` matched nothing (directory listing failed)
while literal paths worked. The playground names `src/main.dz` literally, so it does not
depend on listing directories.

The shared C++ cache (T-0182) used process IDs to name its temporary files. WASI builds
now use randomly seeded names for the same atomic writes. The website runs
`dz cpp --no-line-directives` under WASI during its checks to exercise the same code
generation path as the playground.

## Raised on 2026-09-12

Struct inheritance is done (r30). What follows is the tooling the language needs before it
can be worked in seriously, raised by the user on 2026-09-12 and sized here against what
the compiler actually does today.

### Already there, and what was added

- **Build modes were already in the manifest** — `[build] optimize = "debug" | "release" |
  "shipping"`, reaching the C++ compiler as `-O0 -g` / `-O2` / `-O3 -DNDEBUG`. What was
  missing was a way to choose one without editing the manifest, so `dz run`, `dz build` and
  `dz cpp` now take `--debug` / `--release` / `--shipping`. The override applies to **every
  module**, not just the root: one command builds one program, and a dependency left at a
  different optimisation level is the classic way to get a binary that matches neither
  setting. **Done.**
- **Submodules already work, in exactly the shape asked about.** A package with a `libs/`
  folder of Dazzle modules is `[dependencies] engine = { path = "libs/engine" }`, with the
  dependency graph, cycle detection and per-module visibility already built on it —
  `tests/workspace/good` *is* a `game` with `libs/engine` and `libs/math`. Include dirs,
  defines and `[cpp.libs]` recipes are inherited through those edges too (r19), so a Dazzle
  module wrapping a C++ library passes its build settings to whatever depends on it.
  **Nothing to do.**

### M14 — `dz test` ✅ done

`#[test] fn name() { … }`, written beside the code it tests. It passes by returning and
fails by panicking, which needed no new machinery: `panic` already aborts with a location
(§9.8).

- **One process per test.** A panic aborts and there are no exceptions to catch (§16.5), so
  a runner that called every test in one process would stop at the first failure and report
  nothing about the rest. The generated entry point therefore runs *one* test per
  invocation, named on the command line, and lists them with `--list`; `dz test` lists,
  then spawns once per name. It costs a process per test and buys a complete report — and
  isolates a test that corrupts memory from the ones after it.
- **A normal build leaves the tests out entirely**, which is the half that is easy to lose:
  `dz_cpp::Mode::Program` skips a `#[test]` item, `Mode::Tests` emits it and generates the
  runner instead of calling the program's `main`. Both halves are asserted — the fixture's
  `expected.txt` covers the program side and `dz_test_runs_the_projects_tests` greps the
  generated C++ for a test's name.
- The test binary builds into `build/test/`, so `dz test` never overwrites the program's
  objects and a later `dz run` does not relink a test entry point.
- `dz test [path] [filter]` filters by substring; the build-mode flags work here too, so
  `dz test . --release` is how you check that a release build still passes.
- **Where tests live was a decision, and a deliberately reversible one.** Beside the code
  needs no manifest change — `sources` already globs `src/**` — and adding a `tests/`
  source root later is purely additive rather than a reversal.

The one thing still missing is `assert`, which is typed but not emitted (a deferral-register row, M12);
until then a test says what went wrong with `panic`, which is what the runner reports.


1. `#[test]` on a `fn` with no parameters and no return, checked as one: a test that takes
   an argument or returns a value is an error at the attribute, not at the call.
2. Tests are **excluded from a normal build** — `dz build` must not link them — and are the
   only entry points `dz test` generates a `main` for. That means a second codegen
   configuration, which is also what M15 needs.
3. A failure is a `panic` (§9.8), which already aborts with a location, so the first
   version needs no assertion machinery beyond `assert` becoming real (a deferral-register row, M12).
4. Reporting: name, pass/fail, counts, non-zero exit. Running each test in its own process
   is what makes a panic recoverable; doing it in-process is faster and cannot survive the
   first abort. Start with one process per binary and a fail-fast report, since that is
   what a compiler's own test suite needs first.

**Open question for the user:** where do tests live? Beside the code in the same file is
simplest and keeps a test next to what it tests; a `tests/` directory per module matches
the way this repo's own corpora are organised. It changes what `sources` means, so it is a
manifest decision rather than a compiler one.

### M15 — `dz bench`, and what the guarantees cost ✅ done

`#[bench] fn name() { … }`, timed by `dz bench`. The same shape as `#[test]` and sharing
its machinery: `dz_cpp::Mode` picks which attribute a build keeps, and a program keeps
neither.

**What makes a measurement trustworthy, and what was needed for each:**

- **`--release` by default.** Timing `-O0` measures a build nobody ships. `dz bench
  --debug` is still there for anyone who wants to know what the debug build costs.
- **A calibrated iteration count.** Timing a cheap body once measures the clock, so the
  count doubles until a batch lasts 50ms.
- **The fastest of five batches**, not the mean. A machine running other work perturbs a
  batch upward and never downward, so the minimum is the closest thing to the body's own
  cost that a shared machine can show. This was not a theoretical worry: before it, one
  pair reported 550ns and 1171ns for the same work on consecutive runs.
- **`blackbox`, a new builtin** (§21 r31). A benchmark has two ways to measure nothing —
  its result is never read, so the work computing it may be deleted; its input is usually
  a literal, so the answer may be folded at compile time. A *void* barrier only fixes the
  first, and the first version of this was exactly that: it reported 5.40ns and 5.39ns for
  loops of 1000 and 10 iterations. Returning the value fixes both.
- **A monotonic clock** in the shim, `now_nanos`, defined in the `.cpp` so `<chrono>`
  reaches one translation unit rather than every build.

### The comparison suite, and what it says

`tests/bench` is the point of the milestone. Each benchmark is a **pair** — one Dazzle,
one calling hand-written C++ vendored in `vendor/baseline` — compiled by `dz` at the same
optimisation level into the same binary and timed by the same clock. `main` prints each
pair's two results side by side, and `the_benchmark_suite_agrees_with_its_cpp_baseline`
asserts they match: two benchmarks computing different things measure nothing.

Getting this honest took two corrections, both worth recording because both produced
confident wrong answers first:

1. **The baseline needed the same barrier.** With `blackbox` inside the Dazzle loop and
   nothing inside the C++ one, the compiler closed the C++ loop into a formula and reported
   3.38ns for 1024 iterations — physically impossible, and it would have been written up as
   "RAII is 166× slower in Dazzle". `barrier()` in `baseline.cpp` matches `blackbox`.
2. **The length had to be opaque on both sides.** The Dazzle half read a `const`, so it
   could specialise on a length the C++ half received at run time. Both now take it through
   `blackbox`.

With those fixed, the three pairs land **within a few percent of each other**: a `drop`
costs what a C++ destructor costs, a `virtual` call costs what a C++ virtual call costs,
and bounds-checked indexing costs no more than unchecked C++ on this machine — the check
*is* emitted (`::dz::index` is there in the generated code), the compiler simply makes it
free in this loop. Those are results from one machine and one compiler; the suite exists so
the claim can be re-checked rather than believed.

**Still owed:** a generic-instantiation pair, and somewhere to track the numbers over time
so a regression is visible. A single run is a snapshot, not a baseline.

## CI — GitHub Actions across Linux, macOS and Windows ✅ running

`.github/workflows/ci.yml`: build, clippy with `-D warnings`, the test suite, and `dz test`
and `dz bench` driven as a user would meet them, on `ubuntu-latest`, `macos-latest` and
`windows-latest`. `fail-fast` is off, because one platform failing is a fact worth having
about the other two.

**It has found eight bugs across its first runs, three of them in the compiler rather
than in the workflow** — every one of them invisible on Windows, which is what the matrix was for.

| Where | What | Why it only showed up there |
|---|---|---|
| shim | **`println("{}", xs.len)` did not compile on macOS.** `write_value` was overloaded on `int32_t`, `uint64_t` and the rest, which are *aliases*: on macOS `size_t` is `unsigned long` while `uint64_t` is `unsigned long long`, so a `usize` matched no overload exactly and the call was ambiguous | On Windows and Linux x86-64 `size_t` happens to alias one of the fixed-width names, so the set covered it by luck |
| importer | **No `import cpp` worked on macOS**: "'assert.h' file not found". The C and C++ standard headers live inside the active SDK there, and libclang does not run `xcrun` to find it the way the `clang` driver does | Only macOS puts the standard headers behind an SDK path |
| tests | **`#panic` fixtures failed on Windows.** The marker was stripped with `strip_prefix("#panic\n")` *before* normalising, and git checks `expected.txt` out with CRLF on Windows — so the marker stayed in the expected text and the test looked for the literal "#panic" in the program's own stderr | `.gitattributes` forced LF for `.dz` and `.snap` but not `expected.txt` |
| tests | **A snapshot pinned the operating system's wording.** `cannot read …: The system cannot find the path specified. (os error 3)` on Windows is `No such file or directory (os error 2)` elsewhere, so the snapshot failed everywhere it had not been recorded | The message comes from the OS, not from Dazzle |
| tests | **The compiler-precedence test passed vacuously.** `DZ_CXX` sits above the manifest in the order it checks, and CI sets it for the whole job — so the manifest levels were unobservable | It passed locally only because that machine had no `DZ_CXX` set |
| recipe | **raylib did not build on Linux or macOS.** On Linux GLFW refuses to guess a backend and stops at `#error "Cannot disable Wayland and X11 at the same time"` — it needed `_GLFW_X11` in `defines`. On macOS `rglfw.c` includes GLFW's Cocoa backend, five Objective-C `.m` files, so the translation unit has to be compiled as Objective-C despite its `.c` name | Windows selects its backend from the platform macros and has no Objective-C |
| layout | **`dz bench` could not run on Linux or macOS**: "cannot create `build/bench/cpp`: Not a directory". The built program sat in `build/`, so a module named `bench` *was* the file `build/bench` — the very directory the harness needed. The executable moved to `build/bin/` (§21 r35), leaving `build/` to directories alone | Windows names it `bench.exe`, so the two never met |
| workflow | **libclang was never found on Linux**, so every interop test reported `DZ0703` and *skipped*. `llvm-config --libdir` produced an empty string: Ubuntu installs it versioned (`llvm-config-18`) and the bare name is absent | — |

raylib needed a new recipe key to be buildable at all on macOS: **`flags`** (§21 r34),
raw compiler flags for a library's own sources. Nothing a `define` can say makes a `.c`
file compile as Objective-C, and raylib's own Makefile passes the same `-x objective-c`.

The other fixes: `write_value` and `write_hex` are now overloaded on C++'s ten **fundamental**
integer types, which are always ten distinct types and which every `intN_t`/`size_t`/
`ptrdiff_t` aliases exactly one of — so the set covers all of them on every platform, and
needs no `PRId32`-style macros to do it. The importer passes `-isysroot` from `xcrun` on
macOS. The run-test normalises before stripping, and `expected.txt` is `eol=lf` in
`.gitattributes`. The precedence test clears `DZ_CXX`, and the resolve snapshot redacts the OS's own
message — which stays in the *diagnostic*, where "permission denied" against "not
found" is something a user needs to be told. CI finds libclang by locating the
library rather than asking `llvm-config`, and **fails the job** when it cannot — a skipped
interop suite reads as a pass, which is the worst way for this to go wrong.

What writing it turned up, all of it fixed here rather than left for CI to discover:

- **`tests/run/cinterop_rgfw` could only ever link on Windows.** Its recipe listed
  `opengl32` and `gdi32` as plain `link_libs`, which apply on every platform; nothing
  else has those libraries. They are now in a `target.windows` section, with the X11 and
  Cocoa equivalents beside them.
- **macOS could not have linked either fixture**, because a macOS system library is a
  *framework* and `link_libs` becomes `-lNAME`, which finds nothing. Hence **`frameworks`**
  in a recipe (§15.1), linked as `-framework NAME`. `raylib`'s and `rgfw`'s macOS sections
  now name the ones GLFW's Cocoa backend needs; without them the link fails with undefined
  Objective-C symbols, which name nothing that looks like a missing framework.
- **No `cargo fmt --check` step**, deliberately. This repository is hand-formatted to a
  wider style than rustfmt's default: running it rewrites nearly every file, including ones
  untouched for months. Adopting rustfmt needs a `rustfmt.toml` and a one-time reformat,
  which is a decision rather than a CI step.
- The suite was run against **both** `clang++` and `g++` locally and passes on each, which
  is invariant 7's "more than one compiler" checked rather than assumed. The Linux job
  repeats the suite under `clang++` for the same reason.

Still open:

- **libclang parses with its own default target** (a deferral-register row): on Windows that is MSVC while
  `g++` builds against mingw. CI running both compilers is what should surface it.
- **Lints run on a pinned toolchain.** `-D warnings` against a floating `stable` means any
  new lint Rust ships turns CI red through no change of ours, which is what happened on the
  very first run: 1.98 added `question_mark`. `LINT_TOOLCHAIN` is bumped deliberately.

## The suite runs on every core

`cargo test` parallelises **across** test functions, never inside one, so a test that is a
loop over thousands of cases pins a single core however many the machine has. Four tests
were that shape and were three quarters of the wall time: `tolerant.rs` (~7,200 analyses),
`dz/tests/run.rs` (every project built and run, then 25 fixtures checked warning-clean),
`dz_driver/tests/matrix.rs` (232 placements) and `dz/tests/matrix.rs`. They now spread
their own work over the cores through `dz_driver/tests/parallel/mod.rs`, a work-stealing
`thread::scope` shared by `#[path]` as `feature_matrix` is. A full `cargo test --workspace`
went from **324 s to 77 s** on a 20-core machine.

This is sound because every phase is a pure function of its input (invariant 3) and the two
process-wide caches — `std_tree`'s parsed trees and `dz_cppimport`'s header cache — were
already behind a `OnceLock` and a `Mutex`.

It also exposed a race that had been latent: `hello_world_runs`, `generated_cpp_snapshot`
and `generated_cpp_carries_line_directives_back_to_dazzle` all drove `tests/run/hello/build/`
directly, which `every_program_produces_its_expected_output` builds too — and those already
ran on separate harness threads. Serial timing just made the window rare. They take scratch
copies now, for the reason `copy_fixture` had documented all along. **A test that builds a
fixture must copy it first**; the shared directory is the failure mode, not the parallelism.

## Diagnostics a program can read, and act on (T-0060, T-0062; 2026-10-22)

The first two `llm-tooling` rows, chosen by the user with the r70–r72 batch.

- **`dz check --format=json`** (`dz_diag::render_json`): one JSON document on stdout, a
  diagnostic to a line inside it, with code, severity, message, the primary file/line/column
  flat, every label, notes and helps split, and the fix. Each span is given as byte offsets
  into the file as it is on disk, which is what an edit is applied with, and as 1-based line
  and column in characters. Written by hand — `dz_diag` has no serde — and checked by parsing
  it with `serde_json` in `crates/dz/tests/fix.rs`.
- **Certain fixes and suggestions.** `Fix` gained `certain`. A certain fix resolves the
  diagnostic and nothing else a reader would need to check; a suggestion is a guess an editor
  offers by its title. `Diagnostic::did_you_mean` turns every "did you mean `x`?" in the
  resolver and checker into a suggestion replacing the misspelt name (twelve sites); certain
  fixes were added for an unused variable (`_` in front), `mut fn` and `#println(…)`, beside
  the two that existed (missing switch arms, missing trait members). The parser attaches a
  fix only to tokens of its own file, and `dz_macro::annotate` drops any fix whose edit
  touches a macro invocation's name — the span every token a macro wrote carries.
- **`dz fix [--dry-run]`** applies the certain fixes: per file, last edit first, a fix
  whose edits clash with one already taken skipped whole, never a file not on disk (the
  standard library). It says to run `dz check` again, since a fix can let a later phase run.
- **`dz explain <code>`** (`dz_diag::explain`): the rule is the code's doc comment in
  `codes.rs`, read from the file as compiled; the why and the examples are in
  `crates/dz_diag/explain/*.md`, a `## DZNNNN` section per code with a wrong and a right
  program. `dz_driver/tests/explain.rs` requires a section for every code and compiles every
  example — the wrong one must report exactly its code, the right one nothing — so the text
  cannot drift. Codes no single-file program can produce (manifests, encodings, C++ libraries,
  compiler bugs) carry a `No example:` line instead. Writing them found four compiler bugs,
  listed under r70–r72 in `m12.md`.

## Getting the repository ready to be public (2026-10-22)

The repository moved to the `dazzle-lang` organisation, ahead of being made public.

- **raylib and RGFW are git submodules** in `examples/vendor/`, no longer 527 files of
  raylib copied into `examples/raylib/vendor`. raylib is pinned to its `6.0` tag: the copy
  matched 6.0 except for a newer RGFW backend, which the GLFW build never compiles. RGFW is
  pinned to `d7eb573`, the upstream commit whose `RGFW.h` was byte-identical to the copy.
  `examples/raylib` and `examples/breakout` share the one raylib. CI checks out submodules,
  and `every_example_builds` names `git submodule update --init` when they are missing,
  rather than failing deep inside the recipe. The copies remain in git history. A recipe
  that fetches its own source, which would retire the submodules, is now part of T-0077.
- **The examples were cleaned up.** `raylib` had leftover `List` pushes and an unused
  static. `rgfw` called `RGFW_window_close`, which frees the window, inside the event loop
  and then again after it, so pressing a key was a use-after-free. It now asks the window to
  close and frees it once with `defer`. `books` reimplemented `Buffer` and `List` over
  movies, and is now `ownership`, the README's companion: a growable `Shelf<T>` with `own`,
  a constructor, `drop`, `copy`, growth through `move_out`, a copy and a move, and no leaks
  under `--track-memory`. Breakout's rules moved from `tests/run/breakout_sim/game` to
  `examples/breakout/game`, so an example no longer depends on a test fixture;
  `breakout_sim` points there instead. Every example is now `dz fmt`-clean, and CI checks
  that. Formatting them found T-0081 and T-0082.
- **README**: new sections on modules and imports, and on `own` and the three special
  members with the C++ they become, taken from `dz cpp`'s real output. The stale revision
  number and the "planned" `dz fix`, `dz explain` and `--format=json`, all shipped, are
  gone. Added `LICENSE` (MIT, previously declared only in `Cargo.toml`) and `CONTRIBUTING.md`.

## Field alignment counts the visibility (T-0081; 2026-10-23)

`dz fmt` aligns a run of fields on the width of the longest name, but measured the name
without its `pub`, `protected` or `pub(module)`, so a struct mixing visibilities came out
ragged. It now measures and pads everything before the `:`: visibility, `own` and the name.
`examples/ownership` and `tests/run/ownership` re-format. Four fixtures that had been aligned
by hand the new way were already right. The standard library is not `dz fmt`-clean for other
reasons and was not re-formatted here.

## CI runs once per change (2026-10-23)

CI ran on every pull request and again on the merge into master, and pull requests here are
merged as soon as they open, so every change paid for two runs of up to half an hour and the
PR run was usually cancelled. It now runs only on a push to master, plus by hand
(`gh workflow run CI --ref <branch>`) to try a branch first. A push that touches only the
root Markdown files, `docs/`, `editors/`, `tools/`, `.claude/` or the logo skips it (not
every `.md`: `dz explain` compiles in `crates/dz_diag/explain/*.md`), and a newer push to the
same ref cancels the run still going.

## CI on the pull request again, and linear history (2026-10-23)

The repository now merges pull requests only by rebase, deletes the branch once merged, and
commits carry no per-commit AI credit (the README discloses it once). With rebase-merge, a
PR's commits land on master as new commits whose committer is GitHub, so CI runs on the pull
request again and the job skips a push to master that GitHub committed: each change is still
tested once, on the PR (as merged into master), or on master for a commit pushed there
directly. Both triggers share the same paths-ignore.

## Trailing comments stay where they were written (T-0082; 2026-10-23)

`dz fmt` placed a trailing comment only after the nodes that asked for one — a statement, a
field, a variant — so a comment after a block's `{` went to the next line inside the block,
and one after a `}` to a line of its own. Now any line comment written after code goes at
the end of the last line printed, which is that code: the head of a `fn`, `struct`, `impl`,
`while`, `for` or `#if`, any closing `}`. Blocks inside expressions (`if`, `else`, `case`,
`unsafe`, an `or { e -> }`) are printed by a sub-printer that now starts on the `{`, so the
same rule covers them; `switch x {` takes its comment explicitly, or the first `case` would.
A `fn` whose body is only a comment no longer prints as `{}` with the comment after it.

Trailing comments also keep their column instead of collapsing to one space. Each is
written as a placeholder carrying the column it was written at, and a last pass over the
finished text places it: at that column, counted from its line's indentation so it moves
with a re-indented line, never closer than one space to the code, and with adjacent lines
whose comments were written at one column kept aligned at the column the widest needs. The
placeholder is a private-use character absent from the source, so it can never be mistaken
for one written there. The README's samples, aligned by hand, format unchanged; nothing in
`examples/`, `tests/` or the standard library formats differently.

## CI in a third of the time, and the standard library checked once (2026-10-23)

The Linux job took 29 minutes. Per-step timings put it in three places: `apt-get install`,
7 of them on a day the Ubuntu mirror served `libclang-dev`'s 29 MB at 70 kB/s; the test
suite at 10; and the whole suite again against clang++, another 10. Within the suite,
`dz_driver/tests/tolerant.rs` was six and a half minutes of each pass. Now:

- **Tests build at opt-level 1 in CI** (`CARGO_PROFILE_{DEV,TEST}_OPT_LEVEL`, in the
  workflow and not `Cargo.toml`, so local rebuilds stay fast). Debug assertions and overflow
  checks are separate settings and stay on. `tolerant.rs` went from 293 s to 96 s on an
  8-core machine for 36 s more of build.
- **The clang++ pass runs only `dz/tests/run.rs`**, the one test that reads `DZ_CXX`;
  `matrix.rs` already tries every compiler present, and nothing else compiles C++.
- **`libclang-dev` is installed only when the runner has no libclang**: clang-sys loads
  `libclang.so.1`, which the image's LLVM ships, and the headers and static archives on top
  are what made the download slow.

**The standard library is checked once per thread rather than once per analysis.** With
its trees already cached, checking its bodies was still about 20 of the 44 ms an analysis of
`hello` took — and the editor analyses on every pause in typing. The checker now works in two
layers: the prelude's (`std` and the headers it imports), then everything else, each pass
running over a whole layer before the next starts. Nothing in the prelude's layer can see
past it, so its checker state — the type table, its HIR, the parameter counter, the `impl`
bookkeeping — is a function of the standard library alone, and `dz_check::PreludeLayer`
captures it. `dz_driver` keeps one per thread (the types share names through `Rc`) keyed on
what can change it: the `#if` flags on for `std` (none when a parse error left every `#if`
in place), the `Arc` of each header it imports, and the root's `type_info`, the one root
setting the checker reads. An analysis that matches starts from a copy and checks only the
rest.

That needed the layer's ids to be the same in every workspace, and they were not:
- `libc`, the module `std` imports `stdlib.h` into, was created after every project module,
  so its module id and symbol ids depended on the program. `dz_project::load` now imports
  the prelude's headers straight after adding the prelude, so they are modules 1.. and their
  files follow `std`'s. **`std`'s own `stdlib.h` is therefore read with C++17**, the oldest
  standard the generated code compiles as, rather than the root manifest's `cpp_standard`:
  anything declared there is declared under any later standard too.
- `std`'s 75 files are added to the source map first, before any manifest
  (`Module::embedded_files`), instead of after the manifests of however many modules the
  project has.
- The checker numbered a method's generic parameters after every module's type parameters;
  checking by layer numbers `std`'s first.

`flatten_bases`, `attach_special_impls` and `collect_foreign` each walked the whole
workspace; each now does only its layer, since flattening a type twice gives it its base's
fields twice. Impl overlap is checked only against earlier impls, and `std`'s come first, so
layering changes nothing there. A layer is used only if its symbol count matches the
resolution it is given.

`dz_driver/tests/prelude_cache.rs` holds reuse to being invisible: a program analysed after a
different one must give exactly the diagnostics and HIR dump it gives checked afresh, in both
modes, and a broken program and a clean one never share a layer. It caught a race on its
first run: two threads importing one header for the first time both parsed it, and the
second replaced the first's cache entry, so the first thread's `Arc` never matched again.
`dz_cppimport::import` now keeps an entry another thread made meanwhile, so an unchanged
header is one `Arc` per process — which `Workspace::add_foreign`'s sharing relied on already.

`hello` now analyses in about 29 ms steady, from 44; copying the layer is 3.5 ms of that.
`tolerant.rs` takes 132 s in a debug build (from 293) and 55 s at opt-level 1 (from 96).

## Each generated file its own cached object (T-0102; 2026-11-09)

`dz build` compiled every generated `.cpp` in one command, so `std.cpp` (0.4 MB for
`words`) was compiled again after any edit. Now each file becomes its own object in
`build/obj/dz/`. The objects compile in parallel, are skipped while their inputs are
unchanged, and a separate command links them. The up-to-date check is the vendored
libraries' own (`native::up_to_date`, `write_stamp`): the content of the source and of
every header the depfile names, with the compiler and every flag in the object's name. That
is why the release build's `-flto=auto` and its fallback without it get separate objects.

On `words` (clang++ 21 on Windows, debug), the C++ side of a one-line change went from
1.9 s to 0.26 s of compiling and 0.1 s of linking. A clean build went from 1.9 s to 0.66 s,
since the files now compile at once. `--timings` reports `link` as a phase of its own, and
`tools/bench_programs.py` adds it back into its C++ compiler column. What is left of the
0.2 targets is T-0180, split into T-0181 to T-0184.

## A precompiled `std.h` (T-0181; 2026-11-09)

After T-0102 a one-line change recompiles only the program's own `.cpp`, but that file
still parses `std.h` and the runtime again, about 0.5 MB of C++ for `words`. Now `std.h` is
precompiled once per compiler and flags, into `build/obj/dz/pch-<key>/`, and the program's
files start from it. The folder holds a one-line `std.h` that includes the generated one,
and `std.h.gch` beside it. A file is compiled with `-include <that header>`. g++ then looks
for the `.gch` itself, and clang++'s driver looks for it too and passes it on as
`-include-pch`, so both compilers take the same flags and `dz` never asks which one it has.
Where neither can use it, `-include` still includes the real header, which is why the
one-line header exists.

Only a file whose first include is a generated header that itself starts with `std.h` uses
it: each module's `.cpp` and `dz_main.cpp`. Including `std.h` before anything else changes
nothing for those. `std.cpp` gains little from it, and the runtime's files do not include
`std.h` at all. On a build from clean the header is built while those three compile, and
the program's files start as soon as it is done. Compiles now run as a pool of up to one
per core rather than in batches, so they need not wait for `std.cpp`.

The header is judged as the objects are, by the content of everything its depfile names,
and also by time: clang++ refuses a precompiled header if any input is newer than it, even
with the same contents, so `dz` rebuilds it then. A header the compiler cannot build means
the files compile without it, with a note. A file compiled from it that fails is compiled
again without it, whatever the compiler said, since clang++'s error for a damaged header
does not always say so. Both paths were tried by truncating the `.gch`, on clang++ 21 and
g++ 14. A note from a build attempt that is then thrown away is not printed, such as the
LTO attempt clang++ cannot link on Windows.

On `words` (Windows, release `dz`, debug build, three runs each): with clang++ 21 a
one-line change spends 157 ms in the C++ compiler, from 225 ms, and the whole `dz build`
takes 390 ms, from 460 ms. With g++ 14 the same change takes 400 ms, from 530 ms. A build
from clean is unchanged on clang++ (0.50 s, waiting on `dz_native.cpp` and `windows.h`) and
went from 1.62 s to 1.50 s on g++. Of the 157 ms, `words.cpp` compiles in about 100 ms. The
rest is checking which objects are up to date, which hashes every header each object's
depfile names, hundreds of them for `dz_native.cpp`'s `windows.h`.

**A module's library headers too.** In `examples/sdl3` the `std.h` header did little: a
recompile of `scene.cpp` went from 500 ms to 430 ms on clang++. The module's header goes on
to include `<SDL3/SDL.h>`, glad and ImGui, and an empty module including only that header
takes 300 ms to compile with `std.h` precompiled, but 85 ms with those headers precompiled
as well. So `start_of` now reads a module header's whole opening run of includes: the
runtime and `std.h`, then any `<…>` headers, ending at the first line that is anything else,
such as another module's header (`breakout.h` includes `game.h` first, so it stays with
`std.h`'s). Each distinct run is precompiled once, keyed by its text with the compiler and
flags, so modules importing the same libraries share it. Each file gets only its own
module's headers, never a union of them all: raylib defines `PI` and `RED` as macros, which
would break a module that never imported it.

That header takes longer to build than a file takes to compile from `std.h`'s: 0.48 s for
SDL3 and ImGui on clang++, 1.5 s on g++. Built first, it would slow down a build from clean
and the first edit. So it is built *alongside*: a file whose set is not built yet compiles
from `std.h`'s header while its set's is built, and uses it from the next build on. A file
whose object from `std.h`'s header is still up to date keeps it, so the build after the
header appears recompiles nothing. A set is built only when one of its files needs
compiling, so a module never edited never pays for it.

On `examples/sdl3` (clang++ 21, debug, release `dz`) a one-line change spends 265 ms in the
C++ compiler, from 500 ms before T-0181. The whole `dz build` is still about 1.2 s. Most of
the rest is not compiling: 420 ms importing the C headers through libclang (T-0101), 210 ms
checking SDL3's CMake build, and 90–270 ms linking. On `examples/raylib` an edit compiles in
95 ms on clang++ and 155 ms on g++. A corrupted library header was refused, the build went on
without it, and the next build rebuilt it, on both compilers.

## One compiled `std` for every project (T-0182; 2026-11-09)

After T-0102 and T-0181 a one-line change was quick, but a build from clean, a new project or
a fresh `dz test` harness still compiled `std.cpp` and precompiled `std.h`: about 0.5 s of a
0.75 s debug build of `words`. The runtime's five files and `std`'s two come out of
`dz_cpp` the same for every program but one in the run corpus, once the `#line` paths are
left out, since an instance of a generic in `std` lives in the module that uses it (spec
§8.4). The `#line` paths were the only difference: they named copies of `std`'s sources in
each project's `build/cpp/std/`.

Now `dz_cpp` marks those seven files `shared`, and `emit_cpp` writes them to a folder of a
per-user cache, `~/.cache/dazzle/std-<hash>/` on Linux (`dz_project::user_cache_dir`;
`DZ_CACHE_DIR` moves it). The hash is of their contents, and of `std`'s sources when
`#line`s name them, so the copies a debugger opens are the ones compiled. The sources go in
its `src/`, and the `#line`s name them there, so every project's files are the same bytes.
`compile` compiles the shared files from the folder, and precompiles `std.h` there, into
its `obj/`. The program's own files and the module headers' precompiled sets stay in
`build/obj/dz/`. `build/cpp` still gets a copy of every file: a module header includes
`std.h` from beside it, and the folder stays the whole program's C++. A file compiled from
the shared precompiled `std.h` then reaches the project's own copy through its module
header, and the include guard, `DZ_STD_H`, skips it.

Keying by contents means nothing had to be listed. The one program in the corpus that
differs, `elements_guard` with `check_trusted = true`, simply gets a folder of its own, as
do `--track-memory`, `DZ_REGIONS=0`, a harness and a build without `#line`s. That turned out
to matter for pruning: a full `cargo test` uses about ten folders at once. So the cache
keeps the 8 most recently used and never removes one used within the hour, judged by a
`used` file each build rewrites.

Several `dz` processes now write one folder, which the test suite does constantly. So
nothing in it is written in place: an object and its depfile are compiled to a name with
the process id appended and renamed onto theirs, then the stamp is written the same way.
A precompiled header is built the same way, which also retires the old rule of deleting
its stamp before rebuilding it. Where Windows refuses the rename because another process
has the old file open, that file was made from the same inputs, so it is used, or this
build links its own copy and deletes it after.

On Linux (Ryzen 7 H 255, release `dz`, median of three, `master` and this measured back to
back), a build from clean of `words` went from 0.76 s to 0.37 s in debug and from 1.21 s to
0.61 s in release with clang++ 19, against 0.28 s and 0.42 s for the C++ version. With g++
14, 0.88 s to 0.39 s and 1.11 s to 0.75 s. `astar` and `expr` moved the same way. A build
from clean now costs what a one-line change does, which T-0180's second target needed.

## The LTO fallback remembered (T-0183; 2026-11-09)

A release build that cannot link with `-flto=auto` (clang++ targeting MSVC without `lld`) is
built again without it. That compiled everything twice on every build from clean. Now, when
the second build succeeds, a `no-lto-<key>` file in the shared folder's `obj/` says so, keyed
by the compiler and every flag. Later builds skip the attempt, and the note names the file
to delete to try again. Only a success is remembered: a link missing a definition fails
without LTO too, and must not turn it off for good. The test stands in for the compiler
with a script that fails any link given `-flto=auto`, so it runs only on Unix.

## Imported headers kept on disk (T-0101; 2026-11-09)

Every `dz` process loaded libclang and parsed `stdlib.h` again for `std`, about 85–115 ms of
a build whose own phases take 90, and 300 ms for `examples/sdl3`'s SDL3 and ImGui. The
importer's in-process cache now has a second level in `headers/` of the per-user cache: one
JSON file per import (serde, already a workspace dependency, now derived on `Header` and
everything in it). An entry holds every file the parse read, by size, time and hash. It is
used while each file holds the same contents, checking size and time first and hashing only
a file whose time changed. On a hit libclang is not loaded at all.

The key is the in-process one plus the `dz` executable's path, size and time, because the
importer's own logic decides what a header becomes, and a compiler being worked on changes
it, and `LIBCLANG_PATH`. It cannot name the libclang the search would find without loading
it. A different libclang's own headers are among the files read, so replacing one changes
them; an entry from another libclang whose files are all still in place is used, giving
what that one read from the same headers, which for C declarations is the same.

The phase went from 115 ms to 2 ms on `words` and from 298 ms to 18 ms on `examples/sdl3`.

## Build time at scale (T-0012; 2026-11-09)

Every build-time number so far came from programs of one file, which is C++'s best case.
`tools/bench_scale.py` generates a project of N modules, about 510 lines of Dazzle each
(structs with methods, `Eq` and `Ord`, a generic container over each struct, an enum with a
`switch`, a `HashMap`, calls into the module before it and the one at half its index), and
the same program in C++, one header and one source per module. The C++ half is built as
`make -j` builds a plain project: each source compiled on its own when it or a header it
includes is newer than its object, with no precompiled headers. Both halves print a
checksum and must agree. Four debug builds of each: from clean, nothing changed, the leaf
module edited, the root module edited. `tests/bench_programs/SCALE.md` has the results.

Dazzle does not scale yet. At 10 modules it is 2.5× C++ from clean and close after an edit;
at 100 modules (51 000 lines, clang++) a build from clean is 60 s against 5.3 s, nothing
changed 8.8 s against 0.05 s, the leaf edited 15 s against 1.1 s. Three causes, filed as
T-0185 to T-0187. The largest: a module's header holds every method of every generic
instance it needs, 1 100 lines for each `List<T>`, so a 500-line module gets a 10 600-line
header, and each module's `.cpp` parses the headers of every module beneath it. Then the
up-to-date check hashes every one of those headers again for each object on every build,
3.2 s at 100 modules with nothing changed. And emitting, ownership, placement and
instantiation nearly triple each time the project doubles.

It also found that `#line` directives named sources as the project's path was spelled on
the command line, so `dz build game` after `dz build /full/path/game` changed every
generated file and compiled each one again. `emit_cpp`'s `#line` rewriting, which already
renamed `std`'s pseudo-paths, now also makes every relative source path absolute, through
one lookup per directive. Panic locations have the same trouble, but what they print is the
program's output, so that is T-0188, a question for the user.

The 0.2 work, measured on it (clang++, 10 modules): before T-0102 every build took 9.7 s,
edit or not, since all the generated C++ was compiled in one command. After T-0102 and
T-0181, 0.6 s with nothing changed and 0.8–1.9 s otherwise. T-0182, T-0183 and T-0101 move
it by 0.1–0.3 s, since at this size `std` is a small part of the build.

## Up to date by size and time, and no link when nothing changed (T-0186; 2026-11-09)

T-0102's check read and hashed every file an object's depfile names, on every build. In
T-0012's 100-module project each object names every header beneath it, so a build with
nothing changed spent 3.2 s hashing. A stamp line now holds the file's size and time beside
its hash. A file with the same size and time is taken as unchanged when that time is at
least 2 s older than the stamp; any other is hashed, as before. The margin is git's answer to
"racy" index entries: on a file system whose clock ticks every 2 s, a file written twice in
one tick keeps its time. The generated files are written just before they are compiled, so
their first stamp often cannot trust them; a stamp that needed hashing and still holds is
written again, and the next build goes by the times. A stamp in the old format means
compiling again, never a guess.

The link is skipped too when nothing it names changed: the command, and the size and time of
each object and library, kept in `build/obj/dz/link-<exe>.stamp`, which is removed before a
link and written after one succeeds.

At 100 modules with nothing changed, the C++ compiler phase went from 3.2 s to 28 ms and the
link from 0.38 s to 0.2 ms. The 4.5 s left is Dazzle's own phases (T-0187).

## Instance bodies out of headers (T-0185; 2026-11-09)

T-0012 found that a 500-line module got a 10 600-line header: every method of every generic
instance it needed, `inline`, 1 100 lines for each `List<T>`. Every module above it includes
that header, so the C++ compile grew with the square of the project, 60 s from clean at 100
modules against 5.3 s for C++.

Now an instance's type and its methods' declarations stay in each needing module's header,
behind its guard, and the bodies are defined once in the program, as ordinary functions, in
the file of the first module emitted that needs them. The prelude is module 0, so `std`'s own
instances stay in `std.cpp`, which T-0182 needs to be the same for every program. One helper,
`place_instance_body`, does it for a type's members, a generic function, a generic impl's
methods and a generic method. It emits the body as a plain module's would be: `emit_body`
already sends a `#[inline]` body to the header, and associated constants always go there, so
what lands in the header is wrapped in an `_INLINE` guard in every needing module's header,
and the rest goes to the owner's file, in the generic's namespace (`cpp_chunks`). A set of
`_DEF` guards shared by every module's emitter says which file owns what.

At 100 modules (clang++, debug), from clean went from 60 s to 12.2 s, an edit to the leaf
module from 15.2 s to 6.0 s, and with T-0186 nothing changed from 8.8 s to 4.8 s. The C++ side
of an edit is now 1.0–1.3 s, against C++'s 1.0–1.1 s; the rest is Dazzle's own phases.

What it cost: an ordinary function is compiled even when nothing calls it, where an unused
`inline` one was not, so a small program's debug rebuild got 0.03–0.06 s slower. And g++
inlines less: `astar` with g++ went from 352 ms to 396 ms. g++ at -O2 inlines a function not
declared `inline` up to 15 instructions against 70, and counts a body that must stay as more
growth. Two tries failed. Marking the bodies `inline __attribute__((used))` changed nothing for
g++, and clang++ then emitted only one of a destructor's two symbols, failing the link.
Raising g++'s budget for functions not declared inline (`--param max-inline-insns-auto=70`)
made `astar` faster than ever, 329 ms, but made `words` print a wrong checksum, and crash
with `DZ_REGIONS=0` — and so did the code from before T-0185 with the same flag, so that is a
bug of its own, T-0189, found rather than caused. Doing what C++ does, each file defining
`inline` exactly the instance methods it calls, would win both back: T-0190.

One `cargo test` run after the change saw `timings_name_every_phase_on_standard_error` fail
once, on a cold cache, while dozens of builds made the new shared `std` at once; it did not
recur in three runs from an empty cache. The test prints `dz`'s whole output when it fails.

## `destroy` of a word ended its lifetime (T-0189; 2026-11-09)

While measuring T-0185, giving g++ a larger inline budget made `words` print a wrong checksum,
and crash with `DZ_REGIONS=0`; the code from before T-0185 did the same. Every sanitizer hid
it. glibc reported "corrupted top size", so something wrote past the newest heap block. With
10 words there were four allocations; a hardware watchpoint on the eight bytes past the last
one caught `String::set_len` writing the text's zero at offset 41 of a 32-byte buffer.

`make_room` had stored the new capacity, 32 then more, into `m_store[1]`, and `set_len` then
`destroy`s that word, a no-op kept as a signal to the ties check (§6.7). The runtime's
`destroy` was `x.~T()`, a pseudo-destructor on a `size_t`, which ends the object's lifetime;
g++ deletes a store followed by the end of its object's lifetime as dead. Inlined together,
the store vanished and the string kept a stale capacity. Reduced to a dozen lines, g++ -O2
prints 0 for a word just set to 41, and warns it is used uninitialised; clang++ prints 41.

`destroy` now runs a destructor only for a class or union (`__is_class`, `__is_union`, which
GCC, Clang and MSVC share), and `move_out` goes through it. The reduced program is the test,
compiled against the runtime with each compiler present.

## g++'s inline budget for Dazzle's code (T-0190, the first half; 2026-11-09)

T-0185 made a generic instance's methods ordinary functions in one file, where they had been
`inline` in headers, and `astar` with g++ ran 12% slower: at -O2 g++ inlines a function not
declared `inline` only up to 15 instructions, against 70 for one that is. An optimised build
with g++ now passes `--param max-inline-insns-auto=70` for Dazzle's own code, the budget of a
declared-`inline` function. All three benchmark programs then run faster than before T-0185
or after it: `astar` 330 ms (352 before, 399 after), `expr` 151 ms (160), `words` 155 ms (165).
A release build takes 0.1–0.17 s longer. clang++ was not slower, and warns at the flag, so g++
is told apart by what `--version` says, which also keeps macOS's `g++`, which is clang, out.

The other half, writing only the instance methods each file calls, is still open. The first
attempt at this flag found T-0189 rather than a speed-up; with that fixed it is safe. What
makes the other half hard is in T-0190: the C++ uses of a member the emitter never writes,
a destructor of a field of a struct held by value in another module among them.

## Dazzle's own phases grow with the program (T-0187; 2026-11-11)

T-0012 found emitting, ownership, placement and instantiation nearly tripling each time the
generated project doubled: 4.5 s of every build at 100 modules, an edit or not. With `perf`
not allowed on the machine, a few hundred stacks sampled with gdb from a release `dz` with
line tables found three causes.

`TypeTable::impls_for`, under every question of whether a type implements a trait, tried
every `impl` in the program. Ownership's `elements_in`, placement, instantiation and emit
all ask it about every type they meet, and every module adds implementations, so the cost
grew with the square of the program: 59% of the time at 100 modules. The implementations are
now also kept by the head of their type, a declaration or a shape such as a pointer or
`i32` (`impls_by_head`), and only those with the type's head, and any for a bare
parameter, are tried. `match_ty` never matches a type against a pattern with another head,
so every answer, and its order, is what it was.

`place_instance_body` (T-0185) emitted an instance's bodies for every module that needs the
instance and kept them only in the first, since the others need just the `#[inline]` part in
their header. `emit_body` now skips the rest there (`inline_only`). The generated C++ is
the same except for the numbers in temporaries' names, which changes every file once.

And `dz build` spent 0.1 s at 100 modules freeing the analysis just before exiting. It is
now left to the operating system, as rustc does.

Dazzle's phases now double when the project doubles: 0.24, 0.50, 0.96 and 1.89 s at 10, 25,
50 and 100 modules, where they were 0.31, 0.75, 1.71 and 4.5 s. At 100 modules (clang++,
debug), nothing changed went from 4.8 s to 2.1 s, an edit to the leaf module from 6.0 s to
3.3 s and from clean from 12.2 s to 9.5 s, against 0.05 s, 1.1 s and 5.3 s for C++
(`tests/bench_programs/SCALE.md`). Small programs gain too: the phases of `hello` went from
75 to 65 ms, and those of the benchmark programs from 90-101 to 74-80 ms. What is left at
scale is one copy of each instance's body in `dz_mono` and emitting it, both linear, and
re-analysing what an edit did not touch, which is T-0023.

A second round the same day took emit's constant factors, profiled this time with the real
release settings (thin LTO, one codegen unit) plus line tables, since the first round's
build without LTO had made clones look three times as costly as they are. Declaring an
instance's methods in a header walked each method's whole body to name its locals, where
only the parameters' names are needed and nothing after them changes those (`param_names`).
The instances a call reaches were found by scanning every module's (`Mono::instance` and
its two siblings now look them up by declaration). And a struct's signature and each node
`Namer` visits were cloned rather than borrowed. Emit at 100 modules went from 0.79 s to
0.69 s, all of Dazzle's phases from 1.82 s to 1.72 s, and a small program's by 3-8%; the
C++ is byte for byte the same. What is left is spread thin: a quarter of the time is emitting
each instance's body once, which is output the program needs, and the rest has no
single place. The next large step is not a constant factor: running phases on several
threads needs `Ty`'s `Rc` to become `Arc`, and skipping the modules an edit did not touch
is T-0023.

## A build with nothing changed skips analysis (T-0192; 2026-11-11)

Stage 1 of the plan to make a build cost what changed rather than how big the program is.
Every `dz build` analysed the whole program before it could learn that nothing needed
compiling: 2 s at T-0012's 100 modules, against 0.05 s for `make`.

A successful `dz build` or `dz run` now writes a build stamp (`crates/dz/src/fresh.rs`),
and the next build with the same key checks it before anything else. The key is the `dz`
executable (path, size, time and version), the entry as written and the folder `dz` ran
from, the options, and the environment variables that change a build. A rebuilt `dz` is
another key, since it may generate different C++ from the same source; no version has to be
bumped by hand.

The inputs are:
- the C++ compiler, resolved on the `PATH` with links followed, by size and time;
- the executable;
- each source pattern, expanded again, so an added or removed file counts;
- each CMake source tree, by its files' sizes and times;
- every file read, by size, time and hash, under T-0186's rule that a time within 2 s of the
  stamp is not trusted.

The files read are taken from three places:
- the source map: manifests and `.dz` sources, hashed as they were read, so an edit made
  while the build ran is seen;
- `dz_cppimport::files_read`: every file a header import read;
- the link stamp's objects and each object's own stamp: generated C++, library sources, C
  and system headers. Those carry the hashes from when the object was compiled.

The warnings the build printed are kept, and printed again on a skip, as Cargo does.

Two things the tests found:
- A file restored to a size and a time that were already settled cannot be seen by any
  time-based check, `make`'s included. The test pins the case the 2 s rule exists for
  instead: a time too recent to trust.
- Building from beside the project (`dz build hello`) makes a different executable than
  building inside it, 24 bytes apart, because panic locations name sources as the command
  line did (T-0188). So the key holds the entry as written and the folder, and the two are
  different builds.

Measured with a release `dz` and clang++:
- nothing changed in the 100-module project: 2.0 s to 5 ms, the check 0.6–2.3 ms over 910
  files and 100 patterns;
- `tests/run/hello`: 7 ms;
- writing the stamp adds 20–40 ms to a real build.

Not covered yet:
- `dz test`'s binary, whose harness builds through another path;
- `dz cpp` and `dz check`, which analyse because diagnostics are what they are for.

`--timings` shows `up to date` on a skip and `build stamp` on a build;
`tools/bench_programs.py` counts the latter as Dazzle's own work.

**Fixed the same day: on Windows the stamp never matched**, and every `stamp.rs` test
failed in CI. A `glob` line hashed the source list as loading found it, joined to the
current folder with `\`, while the check hashed the list the pattern expands to, spelled
with `/`. The two compare equal as `PathBuf`s on Windows, which is why the write's own
comparison passed, but their text differs. The stamp now hashes the expansion, which is
what the check computes. macOS and Linux spell both alike, so only the Windows job saw it.

## A module's instance bodies in a file of their own (T-0191; 2026-11-11)

Stage 3a of making a build cost what an edit changed. Since T-0185 an instance's bodies are
defined once, in the `.cpp` of the first module that needs them. In `bench_scale.py`'s
100-module project that is 7 000 of the leaf `m099.cpp`'s 7 929 lines, and any edit to one of
the module's own bodies compiled them all again. They are now `<module>.inst.cpp`, an object
of its own; the module's `.cpp` keeps its own 891 lines. The instances' temporaries are
numbered from zero rather than on from the module's code, or a `for` added to `main` would
rename `_dz_i1` in every instance after it and the file would change anyway (the new test
fails without that). A module that is first to need no instance has no file at all: an empty
one would still be a compile and an object to link. `std`'s own instances stay with `std`,
in its shared `std.inst.cpp`. A file starts with its module's header, so it is compiled from
the same precompiled header as the module's `.cpp`, and its object's name (`m099.inst-…`)
cannot meet a module's, since a module's name has no `.`.

Measured on the 100-module project, a leaf edit (`bench_scale.py`'s `edit`, five in a row,
medians), release `dz`, on a machine another session was loading, so the walls are noisy and
the C++ phase is the steadier figure:

| leaf edit | before | after |
|---|---:|---:|
| clang++: C++ compiler | 1.06 s | 0.61 s |
| clang++: whole build | 3.45 s | 2.89 s |
| g++: C++ compiler | 1.84 s | 0.53 s |
| g++: whole build | 6.62 s | 2.94 s |

Only `m099.cpp` is compiled again; `m099.inst.cpp` and `m099.h` are unchanged.

The price is a build from clean. Every one of the 101 modules has instances here, so a build
from clean compiles 101 more files, each parsing its module's header again (0.47 s for the
leaf's): about 105 CPU-seconds before and 152 after on clang++, +45%. On 16 cores that is a
few seconds of wall time; on a laptop with four it is more. A build from clean is rarer than
an edit, and stage 3b, the edited module's header precompiled, does nothing for it, so if it
matters the alternative is to keep a module's instances in its `.cpp` until the module is
first edited, the rule 3b uses for its header.

## An incremental build is checked against a clean one (T-0193; 2026-11-11)

Before any build reuses earlier work for the modules an edit cannot reach, there is a test
that would catch it reusing too much: `crates/dz/tests/incremental.rs`. Each scenario builds
a project, applies one scripted edit, builds again in place, then copies the edited sources
to a folder of their own and builds them from clean. `build/cpp` must be the same byte for
byte, once each folder's own path is replaced (a `#line` names its source by its full path),
and the two programs must print the same thing.

The edits are the ones where one module's change shows up in another's generated code: a
leaf and a root body, the root's signature, a module added and one removed, and a constant,
default argument, field default, `Drop` body and reflected type declared in the root and
used from the module above it. They run on `bench_scale.py generate 10`, whose text is known
exactly, so each edit is a replacement that must match once; and a generic body, a field
default and a reflected field in three `tests/run` projects. A scenario whose edit changes no
generated C++ fails, since it would pass however stale a build was. The scenarios run in
parallel, about 20 s in all, debug, with the per-user `std` cache shared. Every build sets
`DZ_INCREMENTAL` itself (`verify` for the incremental one, `0` for the clean one), which the
compiler does not read yet.

Today's compiler re-analyses everything, so the test passes trivially, as it was meant to.
It found one difference anyway: a removed module's `.h`, `.cpp` and `.inst.cpp` stay in
`build/cpp`. Nothing includes or compiles them, so the program is right, but they are stale
output, and per-module reuse will have to tell a module removed from one left alone. The
test tolerates exactly those files, for a module its edit removed, until T-0194 deletes them.

## The module being edited compiles from its own header (T-0195; 2026-11-11)

Stage 3b. After T-0191 a leaf edit at 100 modules still spent 0.9 s compiling the module's
`.cpp`. Taking the file apart showed where:
- an empty file with the same flags: 0.04 s;
- `#include "m099.h"` alone: 0.47 s, 129 000 lines of module headers beneath it;
- with the module's own 890 lines: 0.52 s.

So the module's own header is now precompiled once the module is being edited, and the next
edit starts from it. This is T-0181's header sets with one more set per file, the module's
header. It is built alongside a compile of a file whose object exists but is stale, and used
from the next build on while it is fresh. A build from clean has no stale objects, so it
builds none and waits for none.

`Pch::prepare` used to write each header's folder when it was asked about. Asking about a
module's header for every module left 101 empty folders, so the folder is written by
`spawn` now. The object compiled from the header before is reused while the file has not
changed, as it already was for a set's.

Leaf edit, the C++ compiler phase, from the second edit on:
- 100 modules, clang++: 0.91 s to 0.24 s;
- 10 modules, clang++: 0.32 s to 0.20 s;
- 10 modules, g++: 0.43 s to 0.14 s.

At 100 modules the whole edit went from 3.3 s to 2.45 s. What is left is Dazzle's own
phases, 1.7 s (stage 2 of the plan), and the link, 0.44 s with GNU `ld` (stage 3c).

## A debug build links with mold or lld (T-0196; 2026-11-11)

Stage 3c. With T-0195, a leaf edit at 100 modules compiled its file in 0.24 s and then spent
0.44 s in GNU `ld`. A debug build on Linux now links with `mold`, else `lld`, when one
is on the `PATH` and the compiler links an empty program with it.

That check runs once per compiler and linker and is cached in the shared cache, keyed by both
files' path, size and time. An upgrade asks again, and an uninstalled linker is not found, so
no build fails because of it. Some cases keep the system's linker:
- optimised builds, whose LTO `lld` cannot link for g++;
- macOS and Windows;
- a `-fuse-ld` the user gave in `DZ_CXXFLAGS`.

Neither linker is on this machine, and fetching `mold`'s release binary to measure it was
refused, so there is no number here. The test stands in a `ld.lld` that records its uses
and runs `ld`, and a `ld.mold` that always fails. It checks the failing one is passed over
and the other is tried once and then used, with clang++ and with g++.

On runners with a bundled LLD, Clang can resolve `-fuse-ld=lld` to its own linker before
looking on `PATH`. Dazzle also passes `--ld-path` to Clang so the probe and the final link
use the executable identified in the cache key.

## An edit finishes only the modules it can affect (T-0197; 2026-11-11)

Stage 2a. After the stamp and the C++-side stages, a leaf edit at 100 modules was still 1.7 s
of Dazzle's own work. Ownership, instantiation and emission were 1.2 s of that, done again
for every module.

**Which modules are skipped.** Each build now records every module it wrote, in
`build/obj/dz/modules-<key>/`, under the stamp's key:
- its sources' hash;
- its files' sizes and times;
- the instance bodies it placed and the ones it defines;
- whether it read the type table;
- its ownership warnings.

The next build reads and checks the whole program as before, then hands the driver a set of
modules to finish (`analyse_selecting`). These are the ones whose record is missing or
stale, or that depend on such a module. Ownership (`check_files`), instantiation
(`monomorphize_only`) and emission (`emit_selected`) run for those and for `std`,
whose files key the shared cache. The others' files are compiled as they are, and their
warnings are printed from their records.

**What could not be skipped.** Placement runs over the whole program: its whole-program pass
`release::whole_functions` reads the placement of every callee, and an edited module calls
into the modules beneath it. That is the 0.29 s left.

**Instance bodies.** Which module defines one depended on emitting every module in order:
the first to need it. The emitter is now told which bodies the kept modules define
(`Selection::claimed`), and an emitted module defers to a kept one before it. It reports
every body it placed. Owners are then worked out again from all modules' needs, and a kept
module whose bodies changed hands is instantiated and emitted too. Anything the rule cannot
explain, or any use of the type table (whose ids follow emission order), emits the whole
program.

**Checks.**
- `DZ_INCREMENTAL=verify` also emits the whole program and fails on any file that differs.
- The edit corpus (T-0193) runs every incremental build with verify on, and passed
  unchanged.
- `crates/dz/tests/reuse.rs` changes a kept file by hand, keeping its size and time, to
  show it really is kept, and that verify refuses it.

**Measured** (`SCALE.md`), a leaf edit at 100 modules: 1.07 s, against 1.10 s for
`make`.
- Dazzle's own phases: 0.56 s. Placement (0.29 s) and the front end are what remain.
- Nothing changed: 0.01 s, against 0.05 s.
- An edit to the root module: 2.32 s. Every module depends on it, so every module is redone,
  even for a body-only edit. That is stage 2b.

The link varied between 0.08 s and 0.44 s across the day with GNU `ld`, for the same
link, so compare its column with care.

## A body-only edit leaves the modules above it alone (T-0198; 2026-11-11)

Stage 2b, the last of the plan. T-0197 redid every module depending on an edited one, so a
body edit to the root of the 100-module project redid all of them: 2.32 s, against 1.0 s
for `make`, which recompiles the one `.cpp`.

**The interface.** A module's record now also holds a hash of what other modules' C++ can be
made from of it, written from its AST:
- declarations and signatures, constants, statics, macros and imports, as text;
- field defaults and default arguments, as text with their line;
- generic items and traits whole, with their line.

The body of a plain function, method or constructor is left out. A module is redone when its
own sources changed, or the interface of anything beneath it did.

Lines are kept only where a position reaches another module, and the corpus showed it does.
`root_body_grows_above_a_generic` grows a body above a generic that only `m001`
instantiates. With lines left out entirely it failed: verify reported `m001.inst.cpp`
differs, its `#line`s naming the moved generic. The first version of that scenario used
`Shelf0<T>`, whose instances the root itself defines, and passed either way. So it now adds
a generic of its own.

**Placement** can carry a body across modules too: whether a callee keeps an argument, or
builds its result whole, comes from the callee's body. So each record also holds a
fingerprint of what placement decided for the module's own bodies
(`BodyPlacement::fingerprint`, which leaves the file's id out), and one for every generic
body. Placement moved before the choice of modules, so `--timings` lists it before
ownership. No scenario in the corpus moves a decision across modules this way, so that part
is held up by verify alone.

**Measured** (`SCALE.md`), at 100 modules:
- a root edit: 2.32 s to 1.08 s, against 1.00 s for `make`;
- a leaf edit: 1.08 s, against 1.10 s;
- nothing changed: 0.01 s, against 0.05 s.

From clean is 13.2 s, against 5.2 s for C++, mostly T-0191's extra translation units.
What remains of an edit at scale is placement, 0.29 s, and the front end, 0.17 s, over the
whole program.

## A build from clean compiles a module's two files as one (T-0199; 2026-11-11)

**Profiled first.** At 100 modules a build from clean was 13.2 s against 5.2 s for C++,
11.3 s of it the C++ compiler. Timing files one at a time, and clang's `-ftime-trace`,
showed it is parsing, not code generation:
- every module's file includes its header, which includes every module header beneath it,
  49 KB each against C++'s 4 KB: `m050.h` alone parses in 0.24 s, `m099.h` in 0.46 s;
- most of that is the `List` instances, each a class with ~45 member declarations whatever
  the program calls: 110 ms of `m050.cpp`'s 167 ms of `ParseClass`, where C++ parses
  `std::vector` once, in 4 ms;
- since T-0191 each module is two files, and both parse it all: `m050` 0.30 s + 0.44 s
  apart, 0.48 s as one file.
- `#line` is 56% of an instance file's bytes and costs nothing measurable.

**The fix here** is the cheapest of the three T-0199 lists. When both of a module's files
need compiling and there are more files to compile than cores, `combine` replaces the pair
with `<module>.both.cpp` in the object folder, which includes both, and links its one
object. With cores to spare two files at once finish sooner than one holding both, so a
small build is as it was. A combined object still up to date stands in for the pair, which
is every module after a clean build: so the count of files to compile leaves those pairs
out, or every later build looks crowded and compiles each edited module combined, as the
first version did (each leaf edit 1.58 s). A body edit then compiles the two apart, the
instance file once. That first edit also precompiles the module's header (T-0195), now told
the module was compiled before by its combined object.

Generated C++ is unchanged, so the edit corpus holds as it was; its 10-module first build
combines on a 16-core machine. Forcing every pair together, the run corpus passed on
clang++ and g++, so a module's two files share no name at file scope. One test fails on g++
before and after: `a_module_being_edited_compiles_from_its_own_header_precompiled`, whose
depfile from g++ does not name the precompiled header.

**Measured** (`SCALE.md`): from clean at 100 modules 13.19 s to 8.99 s (C++: 5.22 s), the
C++ compiler 11.28 s to 7.11 s; at 50, 5.10 s to 3.83 s. Edits as they were. Next is
declaring only the instance methods a program calls, T-0199's second fix.

## An instance has only the methods the program calls (T-0199; 2026-11-11)

T-0199's second fix. Every instance of a generic struct declared every method of the
generic in each header that held it, and its owner's file defined them all: about 45 for a
`List`, against the handful a program calls.

**Which methods.** `dz_mono::called_methods` walks the whole program once: every body but a
generic struct's plain methods is a root, and such a method's body joins once something
counted calls it, by `Method`, `BaseMethod` or `Assoc`. It is per generic and name, not per
instance: a call anywhere, `std` included, keeps the method on every instance. Per instance
would keep about 5 of a `List`'s 36 where this keeps 18, but needs the type arguments
followed through every call, which instantiation only does for the modules a build redoes.

**Why it must be whole-program.** An instance's class is written, under one include guard,
into the header of every module that uses it, and a file gets the first one it includes. So
every header must say the same, and a module the incremental build keeps has the header it
had. The set is folded into the program-wide `templates` fingerprint, which redoes every
module when it changes. Two edit scenarios, `first_call_of_a_method` and
`last_call_of_a_method`, both fail with the fingerprint left out.

**What stays.** `virtual` and `override` methods, since a table of them names each;
constructors, `drop`, `copy` and constants; methods with type parameters of their own,
instantiated per call already; and every method of an instance `std` itself holds, since
`std.h` is shared by every program on the machine (T-0182) and is included before any
module's header, so its full copy is the one every file gets.

The emitter writes no method calls of its own: a `for` loop, an index or an operator goes
through a trait's implementation, which is a root. So a method missed would be a C++
compile error in every build, not a link error in some, and the run corpus passes on
clang++ and g++.

**Measured** (`SCALE.md`): from clean at 100 modules 8.99 s to 7.22 s (C++: 5.24 s); the
C++ compiler 7.11 s to 5.64 s, and Dazzle's own phases 1.81 s to 1.51 s, as fewer instances
are made. `m050`'s two files as one 0.48 s to 0.38 s, against 0.34 s for its C++. What is
left of a clean build's gap is mostly Dazzle's own phases over the whole program.

## GCC records dependencies from precompiled headers (2026-11-12)

Without `-fpch-deps`, GCC used the edited module's precompiled header but left it and
its inputs out of the object's depfile. The object cache uses that file to decide when
to rebuild, and the module header test failed on Linux when it looked for the header
there. `dz` now passes `-fpch-deps` to GCC both when creating and when using the header.
Clang already records these inputs without the flag.

## A removed module's generated files are deleted (T-0103, T-0194; 2026-11-14)

Since T-0087 a build compiles only the files it emitted, so a renamed or removed module no
longer broke it, but its `.cpp`, `.h` and `.inst.cpp` stayed in `build/cpp`, and its objects
in `build/obj/dz`. Now `emit_cpp` ends by deleting every `.cpp` and `.h` in `build/cpp` that
this build's program is not made of (the files emitted, and the kept modules' under T-0197)
and that starts with `// Generated by the Dazzle compiler`, which every generated file does.
A file a user put there has no such line and stays, which is what kept T-0087 from deleting
anything. Each deleted `.cpp`'s objects go with it, found by `object_path`'s
`<stem>-<16 hex>.o` and taking their `.d` and `.stamp` along, and so does the module's
`.both.cpp` with its object (T-0199's two files compiled as one). The build stamp,
`build-<key>.stamp`, has no object, so a module named `build` cannot take it.

T-0193's `module_removed` scenario tolerated exactly those three files; the allowance is
gone, and the scenario fails with the sweep turned off. No `dz clean`: the build itself now
leaves `build/cpp` as a build from clean would.

## Ownership is not run over `std` (T-0025; 2026-11-14)

`dz_flow::check_files` checked every body, `std`'s included, though `std` is the same in
every program and a body is checked against other functions' signatures alone, so nothing a
program declares can change what `std`'s bodies say. Its `sends` and `in x@home` were
already left to the test suite (`check_std_homes`, T-0200); now all of ownership is.
`check_files` skips `std`'s bodies, and `check_std` (replacing `check_std_homes`) runs every
check but unread bindings over them alone. Two tests run it: `dz_flow`'s
`std_is_ownership_clean`, with every `#if` branch in place, and `dz_driver`'s
`std_is_ownership_clean_with_each_branch`, through the real pipeline with `TRACK_MEMORY`
off and on, the one flag `std` branches on. A use after `move` planted in `std/text/join.dz`
fails both.

**Measured**, release `dz check`, median of five: `words` 57.6 ms to 40.0 ms, `astar` 63.1 ms
to 46.4 ms, `expr` 58.0 ms to 41.7 ms; ownership 22–26 ms to 5–9 ms. What is left of
`std`'s cost is its type check (~14 ms) and placement (~6 ms), T-0025's remainder.

## What a small program's rebuild spent besides compiling (T-0025, T-0190; 2026-11-14)

A debug rebuild of `words` after an edit that left its C++ unchanged took 106 ms, of which
the C++ compiler compiled nothing. Five costs, two of them bugs:

- **The C++ compiler was asked `--version` up to three times a build**, 15 ms each: by
  `find_compiler` when none was named, by `is_gcc` for g++'s flags, and again by
  `find_compiler` for the build stamp. `version_of` now keeps the answer in the process and
  in the per-user cache (`compilers/`), under the compiler's resolved file, size and time,
  as the fast-linker probe is (T-0196): an upgrade, or another compiler first on the `PATH`,
  is asked again. The build stamp went from 18 ms to 2 ms.
- **A refreshed stamp was never written** (`native::refreshed`). An object whose inputs
  were written within `SETTLED` of its stamp has them hashed, and the stamp is written again
  so the next build can go by their times. It was written through `shared::write`, which
  skips a file that already holds the text, and a refreshed stamp's text is usually the same,
  so its time never moved and every build hashed again. The shared `std`'s objects are
  always in that state, since one build writes their sources and their stamps: about 3 MB of
  system headers hashed on every build, 20 ms. `shared::replace` writes it regardless, and
  only the inputs that needed hashing are read again, not every one.
- **`std`'s C++ was emitted every build**, 14 of emitting's 20 ms: T-0197's reuse forced
  `std` into every selection, since its files are what name the shared folder (T-0182). Its
  record now names the folder, `Shared::kept` builds from it, and `std` is kept like any
  module when its sources, the root's manifest (whose settings decide `std`'s `#if`s), its
  placement and the generic bodies are as recorded and the folder still holds its files.
  `DZ_INCREMENTAL=verify` builds and `crates/dz/tests/incremental.rs` hold it to a clean
  build. A one-module program is now selective too: it used to emit everything, since its
  one module was all the modules there were.
- **`std`'s checked layer was copied out of the per-thread cache** (`dz_check::check_from`),
  5 ms, in a process that analyses once. `dz build`, `run` and `cpp` call
  `dz_driver::analyse_once`, and the layer is handed over (`check_with`); the editor and the
  tests keep the cache.
- **`std`'s 85 files were parsed one after another**, and their trees copied the same way:
  both now on up to eight threads (`on_every_core`), 10 ms to 5.5 ms.

**Measured**, release `dz`, debug builds, median of seven, `master` and this back to back:

| | `words` | `astar` | `expr` |
|---|---:|---:|---:|
| edit, C++ unchanged (a comment) | 136 → 56 ms | 142 → 62 ms | 136 → 55 ms |
| edit adding a function | 335 → 261 ms | 346 → 270 ms | 337 → 260 ms |
| nothing changed | 6 → 2 ms | 7 → 2 ms | 7 → 2 ms |

What is left of Dazzle's own phases in a small rebuild, about 45 ms: the type check (~11 ms)
and placement (~7 ms), nearly all `std`, which T-0025 now says would need the checked layer
kept on disk.

**A regression at scale, found on the way**: re-running `tools/bench_scale.py` for the
website, a debug build of the 100-module project from clean took 12.0 s, against 7.2 s on
2026-11-11. Bisected, with the project as today's generator writes it (D-0097's `sends`
since r119): 7.7 s at r119, 8.1 s through T-0177, 12.0 s from T-0214. T-0214 let `std`'s
`#[inline]` bodies reach other modules' instances, and made `List`'s accessors `#[inline]`,
so each module's header held `len`, `as_slice` and `as_mut_slice` for each of its `List`
instances, and every module above it parsed them again: `m050.h` 41 KB to 65 KB. At `-O0`
nothing is inlined, so in a debug build they bought nothing. `dz_cpp::Options::
inline_instances` is now off for a debug build (`build::for_build`): an instance's
`#[inline]` bodies, and its constructors that only store their parameters, are defined once,
as its other bodies are (T-0185). Release builds keep them in headers, which is what
vectorises a `List<i32>` loop on clang++. From clean, 12.0 s to 8.1 s. Since the root's
manifest decides `optimize`, every module's record hash now includes it (`reuse::
source_hash`), so changing a build setting there emits every module again rather than keep
files written for the other one.

**T-0190 is closed** with nothing more built: its first cost, unused instance methods
compiled, went with T-0199, and its second, g++'s inlining, with the inline budget. Its
estimate of 0.03–0.06 s left predates T-0199; a body edit now recompiles only the module's
`.cpp`, never its `.inst.cpp`.

## A one-word `Box` (r133; D-0104; T-0229; 2026-11-14)

The user chose, of the four layouts T-0229 laid out, to keep a box's allocator in its
allocation and reach a derived value's drop and size through the vtable, refusing a `Box`
conversion to a base with none, and to fix in the same change a crash found while weighing
them. `Box<T>` is `m_ptr` alone, 8 bytes where it was 24, and `expr`'s `Expr` 32 where it
was 64 (`T::size`, as `sizeof` in the generated C++ says).

- **The header.** `Box(value)` allocates `max(8, alignof(T))` bytes of header and then the
  value, at `max(8, alignof(T))`, and writes a `BoxHeader`, the allocator, in the word just
  before the value, so the drop finds it from `m_ptr` alone whatever the alignment.
- **The size.** The drop asks `dyn_sizeof(m_ptr)` and `dyn_alignof(m_ptr)`, builtins only
  `std` can name (`STD_BUILTIN_FNS`, accepted by resolution only in the prelude). In C++ they
  are `::dz::rt::dyn_size` and `dyn_align`: `p->_dz_size()` where the type has one, else
  `sizeof(T)`, so a box of a plain struct costs nothing at run time. Every polymorphic struct
  now declares `_dz_size` and `_dz_align`, `virtual` in the first polymorphic struct of a
  chain and `override` below it. `destroy` through the box is the virtual destructor.
- **The virtual destructor** was declared only by a polymorphic struct with no base, so a
  struct that added the first `virtual` below a base with none, and had no `drop` of its own,
  had none, and a value deriving from it was destroyed as it. The first polymorphic struct
  of a chain now declares it.
- **`DZ0588`**: a `Box<Derived>` where a `Box<Base>` is wanted, `Base` with no `virtual`
  method. Explained, with `tests/errors`, `typed/` and `typeerrors/` cases. `typed/` had a
  `Box<Panel>` used as a `Box<Widget>`, which has no `virtual`: it moved to a new pair.
- **The crash.** An `Rc<Plain>` or `Box<Plain>` of a `Fancy` adding the first `virtual`
  below `Plain` failed when dropped (`free(): invalid pointer`): `Plain` sits a word into a
  `Fancy`, after its vtable, and the drop function was handed `Plain`'s address as a
  `Fancy`'s. `Rc`'s drop now passes the block, and `drop_value_as<T>` finds the value in
  `RcBlock<T>`; the `Box` conversion is `DZ0588`'s. `tests/run/handle_upcast` has both,
  and `a_tracked_build_reports_leaks_and_bad_frees` runs it tracked.
- **What reads a box.** `release.rs` proved a box's drop only frees by reading `m_drop`'s
  type (T-0218); it now asks of `destroy` whether the type only frees and, when it has a
  vtable, nothing derives from it (`dyn_only_frees`). So a `Box<Shape>` of a `Shape` with no
  `virtual`, which can no longer hold a `Circle`, has its drop skipped in a region; the
  placement test that pinned the opposite gives its `Shape` a `virtual` method. Placement
  found a container's constructor by a field keeping an allocator, which `Box` no longer
  has: `holds_allocator` counts a `Box` as keeping one (`Keeps`).

Measured on every benchmark, a baseline `dz` built from `d49cfef` and this one, back to back
on a quiet machine (`RESULTS.md` is the after):

| Program | Compiler | Before | After | Peak memory before → after |
|---|---|---:|---:|---:|
| expr | clang++ | 137 ms (1.02×) | 140 ms (1.04×) | 140.7 → 141.0 MiB |
| expr | g++ | 134 ms (0.92×) | 127 ms (0.87×) | 141.1 → 140.6 MiB |
| astar, json, raytrace, words | both | | within 2 ms | unchanged |

A first pair agreed (136 → 140 and 133 → 127 ms), its baseline flagged as run on a busy
machine. `expr`'s peak is not its trees: each statement's tree is dropped before the next is
parsed, so what the smaller nodes save is never resident at once. Its g++ release build
went from 0.80 to 0.65 s.

**Why the time barely moved.** The tree work is about a quarter of the run, and most of it is
moving a node up through each parser level and dropping the moved-from, null, box behind.
The old drop reached the value's through a function pointer, so `~Box` was a leaf and both
compilers inlined it everywhere: the old binary has no call to it. The new one destroys the
value directly, which drops its boxes, and a compiler inlines nothing into a recursive call:
clang++'s binary has 43 calls to `~Box`, 4.7% of the run, which is what the smaller nodes
saved. Keeping only the null test in the drop and the rest in a function of its own made
clang++ 136 -> 129.5 ms and g++ 133 -> 134.5 ms, g++ then keeping `Expr`'s drop out of line
instead, so it was not kept. What would fix both is not calling the drop of a value flow
knows was just moved from.

## A move may copy the bytes (r134; D-0105; T-0225; 2026-11-14)

`json` still held 28 MiB more than its C++ half after T-0228. Taken apart with `massif` on
both halves, regions on and off: about 10 MiB is what regions add (chunk slack, not yet
measured further), and most of the rest is how big a new `List` started, room for 4
elements, where libstdc++'s `vector` starts at 1. A first allocation of 2 saved 13 MiB but
cost 9 ms, because a growing `List<Json>` moved each element through a switch on its tag
that resets the source. The user chose to let a move copy the bytes, revising D-0081 and the
line T-0133 drew, and then a first allocation of 2.

- **`T::is_relocatable`** (`TypeQuery::IsRelocatable`, `TypeTable::relocatable`): every type
  but a type parameter, an imported C++ class with a destructor (`cpp_owned`) and an opaque
  handle. Answered where every query is: the checker's table, `dz_cpp`'s folding and
  emission, and `release.rs`'s folding.
- **`List`** grows (`move_to`, through `realloc`), shifts (`shift_up`, `shift_down`) and
  appends relocatable elements as bytes. A copy, `insert_slice` and `extend`, stays on
  `T::is_trivially_copyable`. `grow_to` starts with room for 2 elements up to a KiB.
- **`memcpy` and `memmove` are emitted through `void*`**, so g++'s `-Wclass-memaccess` does
  not warn of a relocation, a type C++ does not call trivially copyable.
- **Tests.** `tests/run/relocate`: short and long `String`s, a `drop` type, one with a vtable,
  a union of nested lists, through growth, `insert`, `remove` and `append`, tracked and in
  the warning-clean set. `tests/run/cppinterop` gains `Anchored`, a C++ class keeping its own
  address, which a `List` moves through its move constructor: a byte move would make it
  report -1. `typed/` and `typeerrors/` have the query. `docs/testing.md`'s audit records the
  one reliance on purpose outside C++'s object model.

Tried and not kept: a region reusing its freed small blocks by size class, which changed
nothing on any benchmark, since none grows small containers inside a region. And `List<T>`
of an imported C++ class needs a default constructor, since `resize` is emitted for the
instance though nothing calls it; `Anchored` has one for that.

Measured on every benchmark, a baseline `dz` built from `e37c032` and this one on a quiet
machine (`RESULTS.md` is the after):

| Program | Compiler | Before | After | Peak memory before → after |
|---|---|---:|---:|---:|
| json | clang++ | 239 ms (1.07×) | 242 ms (1.08×) | 206.6 → 196.4 MiB |
| json | g++ | 258 ms (1.22×) | 257 ms (1.21×) | 206.7 → 195.9 MiB |
| astar, expr, raytrace, words | both | | within 2 ms | unchanged |

With the byte moves and the old first allocation of 4, `json` was 236 and 248 ms and kept
its memory: the user chose the memory.

**Then `Deque` and `HashMap`.** `Deque` grows a relocatable element type by copying its
ring as two runs, from the head to the end of the old array and then from its start;
`HashMap`'s rehash moves each key and value into its new slot with one `memcpy`.
`tests/run/relocate` gained a deque that wraps around before it grows and a map of
`Noisy` values that rehashes, the same on clang++ and g++ and as the compiler before.
Measured against `8a126fa`, no benchmark moved: none grows a deque or a map of
non-trivial elements far enough to show. Filed on the way: T-0230, a `List` of an imported
C++ class with no default constructor does not compile, since an instance has `resize`
whenever any `List` calls it (T-0199).

## The gap to C++ is not safety; a parameter used in place, g++'s unit-growth limit (T-0234; 2026-11-15)

The user asked whether `json` and `raytrace` behind their C++ halves is the price of being
safe. Measured first, then two fixes. Compiler work; no program behaves differently.

**It is not safety.** With `panic`, `panic_bounds` and `panic_len` made
`__builtin_unreachable()` in the generated C++, so every bounds, division and assert test
is deleted, and `-fwrapv -fno-finite-loops -fno-strict-aliasing` reversed, neither program
ran faster on either compiler (`json` 1.07× and 1.24×, `raytrace` 1.07× and 1.07×, as
before). The C++ halves given the three flags did not slow down, and with libstdc++'s
bounds checks on, `json`'s ran 5% faster, which is how much a build moves for no reason.
T-0234 has the tables, `json` by phase, and each cause with what it is worth.

**What it is**: the generated C++ is lowered a statement at a time and the C++ optimiser
clears most of it up, not all. Two of the causes are fixed:

- **A by-value parameter the body moves on, on every path, is used where it is**
  (`moved_out_params` in `dz_cpp/src/lib.rs`). `take_ownership_of_params` moves each owning
  parameter into a binding of the body's own, so it drops at the body's end under every
  ABI. One the body always moves out is empty by then, so where its drop is silent
  (`drops_silently`) the body binds a reference to the parameter. `List::push` moved its
  element into the parameter, into the binding and into the list; now into the parameter
  (built there, when the argument is a temporary) and into the list. The signature is
  unchanged, so trait and `virtual` methods and copyable values qualify. A value with a
  `drop` of the program's own keeps the binding: the first version left it out, and
  `tests/run/discarded_move` failed with one `drop 0` fewer after `push(move(c))`, which is
  what that test is for. `a_parameter_moved_on_is_used_in_place` in `dz/tests/run.rs` holds
  the four cases. Taking the caller's value by `&&`, as a constructor does (T-0097), was 1–2
  ms more on `json` by hand and is not built: a copyable argument that no copy was placed
  for is passed as an lvalue.
- **g++ gets `--param inline-unit-growth=100` in an optimised build** (`dz/src/build.rs`).
  Asked why it left `String::push_str` a call, g++ named `early-inlining-insns`, which
  changed nothing, as `max-inline-insns-single` at 120, 200 and 400 and `-O3` did not. The
  limit that binds is the unit's growth, 40%, which applies to a unit over 10,000
  instructions: under LTO the unit is the program, and with `std` in it a Dazzle program is
  always over, a small C++ program never. At 100, 300 and 1000 the binary is the same one.
  `always_inline` on the nine text functions was 12–14 ms on `json`; this is 17, and
  leaves the choice with the compiler, as §12.8 says.

`RESULTS.md` is the run after both: `json` 257 → 233 ms on g++ (1.21× → 1.13×) and 242 →
234 ms on clang++ (1.08× → 1.06×); the other four programs within a percent, and build
times as they were (`json`'s release build on g++ 1.17 → 1.12 s).

The experiments were whole runs of the generated C++ patched by hand, as T-0222's were.
`perf` was not available (`perf_event_paranoid` is 3 again), so instruction counts came
from `valgrind --tool=callgrind`, which reads the `#line` directives and so reports by
Dazzle source line, and the phases from a timer added to both halves' `main`.

## Values in the shape a C++ programmer writes, and an optional that is not rebuilt (T-0222; 2026-11-15)

Compiler work, no language change: no program behaves differently, and
`tests/run/value_shapes` prints what it printed before, on clang++ and g++. `raytrace` is
0.97× its C++ half on g++ and 1.06× on clang++, from 1.07× on both.

**Three shapes in the generator** (`dz_cpp/src/lib.rs`), the ones T-0222 named after its
hand-written bound:

- **A struct literal by position.** `Vec3{x, y, z}` for a type C++ calls an aggregate,
  where the fields written are the first ones (`struct_literal`). The lambda that zeroed
  a value and assigned each field stays for a field left out in the middle, an imported
  struct, an allocator and a union's variant. Spec §16's sentence on C++20 says so now.
- **A `let` assigned by its branches.** `let x = if …`, `if let`, `switch`, a block or
  an `or` with a value declares `x` and assigns it in each branch (`fills`, `fill`), and
  a block whose value is such a construct writes where its own value goes (`assign_into`).
  The `_dz_val` temporary is left for a `return`, an argument and an operand. The local is
  in scope in its own branches, so `Namer::stmt` claims its name before theirs.
- **A value named where an optional holds it.** `if let h = f()` and `let h = f() or
  return` bind a reference to the payload of the temporary optional, for plain data
  always, and for a value that owns something where `drops_silently` allows, in a block of
  its own so it dies where the `if let` ends.

Measured as one change, 486 → 481 ms on clang++ and nothing on g++. Patching the generated
C++ by hand again found g++'s 40 ms in the runtime (`dz_cpp/src/runtime.rs`):

- **`Opt` is built and assigned from its value by reference**: `Opt(const T&)` and
  `Opt(T&&)` where there was `Opt(T)`, and an assignment from exactly a `T` that writes
  the payload in place. `best = hit` had copied 48 bytes three times.
- **An empty optional of plain data builds no payload** (`OptStore`): a union of the
  payload and an empty struct, so `Opt()` is still `constexpr` in C++17 and writes nothing.

Neither moves g++ alone (668 and 647 ms); together 601, on the old generator's output as
on the new, against 623 for the C++ half. T-0222 has the table, and two things to know
before patching generated C++ again: `dz cpp` writes debug-mode C++, and g++ under LTO
has two layouts of this program that a small edit can flip.

`cpp20_uses_designated_initialisers_and_cpp17_does_not` now pins the positional form and
the lambda where a middle field is left out. The whole suite passes on clang++, `dz`'s own
tests on g++, and every program under AddressSanitizer and UBSan.

`RESULTS.md` is the run after it: `raytrace` 670 → 602 ms on g++ (C++: 623) and 487 →
479 on clang++ (C++: 454). Nothing else moved, measured against the compiler before the
change on the same day. The file's last run was at `7875aab`, before values moved by
default (T-0235), and `json` had gone from 1.06× and 1.13× to 1.01× and 1.06× with that,
and from 195 MiB to 185; this run records it as 0.99× and 1.07×.

## A location is a constant, a float's text is to_chars', a union is built in place (T-0220, T-0225, T-0231; 2026-11-16)

Compiler and runtime work, no language change: every program prints what it printed. Three
items of the run-time list the user set on 2026-11-15, measured mostly by counting
instructions with callgrind, since the machine was busy with other work for much of the day
(load averages up to 29): a count does not change with load, and every timing below is
interleaved runs of both builds in one sitting.

- **A location is a constant of its function (T-0220).** Each `SourceLocation` a body passes
  is one `static constexpr` constant, declared at the body's top once it is known which the
  body uses (`source_location`, `site_consts`), and the runtime's checks (`index`, `div`,
  `rem`, the panics) take it by `const&`: a check stores nothing until it fails, where it
  built the location on the stack every time, on g++ ahead of the test. A Dazzle function's
  `loc: SourceLocation` stays a value: by `const&` too it stopped g++ inlining
  `String::push_str` into `json`'s writer, 3% more instructions.
- **A float's text (T-0225).** For a value from 1e-3 below 2^24 (`f32`) or 1e15 (`f64`),
  `std::to_chars`' own shortest text, when it has no exponent, is written as it is, rather
  than its scientific form taken apart with `atoi` and laid out again. Above 2^24 an `f32`'s
  fixed text is its exact digits, which D-0101 does not write. The same bytes as before on
  226 million values on both compilers; `tests/run/float_text` has each side of each bound.
- **A union built in place, and left plain when moved (T-0231).** `expr` spent 7.5% of its
  instructions on clang++ calling the drop of empty boxes. A non-trivial union's variant
  literal now builds its payload in place by position (`no_payload`), with no temporary
  `Box`es to drop, and a move leaves the source in its first variant, built over the
  moved-from payload without dropping it, where that variant is plain data and the union's
  drops are silent. T-0097 had stopped resetting a moved-from union because the reset was a
  switch, a drop and a construct; this one is two stores.

Instructions against the compiler before (`ac6e719`), clang++ / g++:

| Program | Instructions |
|---|---:|
| `astar` | -2.0% / +0.1% |
| `expr` | -14.2% / -4.6% |
| `json` | -6.4% / -4.6% |
| `raytrace` | level / level |
| `words` | -6.0% / -2.0% |

`RESULTS.md` is the run after, on a quiet machine (load 1.1): `expr` 140 → 128 ms on clang++
(1.04× → 0.96× its C++ half) and level on g++; `json` 221 → 213 ms on clang++ (0.99× ->
0.96×) and 223 → 220 on g++ (1.06×); `words` 0.87× and 0.88× → 0.86× on both; `astar` and
`raytrace` as they were. One cost: `expr`'s release build on g++ from clean is 0.66 → 0.77 s
(C++: 0.51), all of it in the link, where g++'s whole-program pass now inlines more of the
parser; the other programs' builds did not move.

Tried and not kept, each measured: `Box`'s drop split into an inline null test (clang++
-6.8%, g++ +4.1%, as T-0229 found); a constructor taking every field, for a struct C++ does
not call an aggregate (0.4% of `json`'s instructions); and location parameters by `const&`
(above). Found on the way: `dz fmt` dropped a union payload field's default (T-0236, fixed,
and `tests/fmt/items.dz` now has one), and such a default is accepted, never checked and
never applied (T-0237, a question for the user, since §7.5 does not say payload fields take
defaults).

New tests: `a_checks_location_is_a_constant_of_its_function` and
`a_moved_union_is_left_plain_and_a_variant_is_built_in_place` in `dz/tests/run.rs`, and a
union section in `tests/run/value_shapes`, the same output before and after on both
compilers.

## `json`'s reflective writer works out each type once (T-0225; 2026-11-16)

Benchmark work, no compiler or language change. Asked whether reflection could be faster,
the user chose to keep `json`'s writer reflective rather than write `to_json` by hand or
generate it (§13.4). It was redoing, for every value, work whose answer depends only on the
type: comparing the type's name with `"List<"`, reading each field's tag again (and checking
it is UTF-8), and searching a list's fields for `m_data` and `m_len`. `Writer` now prepares
a `Plan` per `TypeId` the first time it meets the type, keys quoted and tags read, and
writing a value only reads it.

Its own instructions halve on both compilers. `json` is 0.93× its C++ half on clang++ (from
0.96×, 2.2% faster) and 1.06× on g++, level: there g++ then kept `String::push_str` out of
line in `Formatter::write_str`, after inlining `make_room` into it, which costs about what
the writer saved. A hand-made `cold, noinline` on `make_room` moved that luck around rather
than removing it (better with this writer, worse with the old). The writer is more code:
the release build from clean is 0.05 s longer on clang++ and 0.15 s on g++ (1.23 s against
C++'s 0.70, inside T-0180's twice). T-0225 has the table.

## A union payload field's default (r136; T-0237), and `main`'s region kept (T-0233; 2026-11-16)

**A language change, r136, the user's choice.** A union payload field may have a default,
as a struct field may. It was accepted before and never checked or applied: a field left out
read zero, and a default of the wrong type compiled. Now:

- **The checker** gives each payload default a body, `BodyOwner::PayloadDefault { owner,
  variant, index }`, checked against the field's type as a struct field's default is
  (`DZ0501` for the wrong type). The new owner joins `FieldDefault` wherever a body's owner
  is matched: monomorphization, placement, ties, the HIR dump.
- **Codegen** writes the default as the payload field's member initialiser
  (`default_value`, shared with struct fields), so a literal that leaves the field out, by
  either of `union_literal`'s paths, and `let u: U` hold it; a function a payload default
  calls is declared first (`field_default_prototypes`). A plain-data union's literal now
  builds its payload before setting the fields written: it set only those, so a field left
  out was whatever the storage held, which a default made reachable.
- **Tests:** `a_payload_default_is_checked_against_its_field` in `dz_check`, the matched
  pair (`Pane` in `typed/`, `Margin` in `typeerrors/`, and the `hir_typed` snapshot's new
  body), and `tests/run/value_shapes`, the same on both compilers and warning-clean.

**`main`'s region, measured again (T-0233).** A value whose region would be `main`'s
outermost block, on the heap instead, built behind a switch: `json` no smaller (187.2 MiB
against 187.7 on clang++, 186.7 against 184.7 on g++) and about 1% slower; the other four
level. The 10 MiB and 4 ms of 2026-11-14 went with r134 and r135. Kept; the switch removed.

## What a move leaves behind, not destroyed where nothing sees it (T-0231; 2026-11-17)

Compiler and runtime work, no language change: every program prints what it printed, drops
of the program's own included. `json`'s convert loop destroyed five moved-from values a
record, each a call into `List<String>`'s out-of-line drop that found it empty. Three go, by
rules that hold for any type whose drops are silent (`drops_silently`):

- **The result an `or` names a local in.** `let r = to_record(…) or return` names `r` where
  the call's `Res<Record>` holds it (T-0225), and that `Res` was destroyed, empty, at the
  end of the block. When `r` is moved out before anything can leave the block
  (`moved_out_locals`), the `Res` is built in `NoDrop`, a union C++ never destroys. On
  failure it holds a default value of its own, which may own memory (a field default can
  allocate), so the failing branch destroys that first.
- **A literal returned from a `!->` function** is built in the result, `Res(BuiltBy, f)`,
  where `good` took a temporary, moved it in and destroyed it.
- **A literal's field moved in from a place** is move-constructed over its default, where
  that default owns nothing (`default_owns_nothing`), rather than assigned, which destroyed
  the default first.

Instructions against the compiler before, the same day, clang++ / g++: `json` -1.6% /
-3.0%, `expr` +0.4% / -0.1%, `astar`, `raytrace` and `words` level. Interleaved at full size,
`json` 205.7 → 203.8 ms on clang++ and 219.2 → 214.9 on g++, and `expr` within 1%.
`RESULTS.md` is the run after (load 1.0): `json` 204 ms on clang++ (0.92×) and 218 on g++
(1.05×), its peak memory 184 MiB on both, from 186 and 188; its ten-run medians do not show
the 2% on g++ that fifteen interleaved runs did. The other programs as they were.

Measured piece by piece, and two pieces not kept: any local moved out so, not only an
`or`'s, built where C++ never destroys it, which gained nothing on `json` and cost `words`
0.2% (clang++ kept `List::exchange`'s held element on the stack, in bytes or in a union);
and a field built by a call over its default, which took the literal's address into the
call, +0.13% on `words`. The variant literal built in the result costs `expr` 0.6% on g++
and saves `json` 1.7%, so it stays. What is left of the five, the `tags` local that an `or
return` can leave before its move and `push`'s by-value parameter, is one call each a record.

New test: `a_moved_out_value_leaves_no_husk_to_destroy` in `dz/tests/run.rs`, which also
holds a printing `drop` to the order it had and the failing branch to no leak.

## `words` in regions on g++: not the regions (T-0165; 2026-11-17)

Measurement only, no change. On 2026-11-04 `words` was 5% slower in regions on g++, and
its heap build on clang++ the slowest of the four. Now clang++'s heap build is 137 ms (from
251) and regions are 2% faster there; on g++ they are about 3% slower, 138 against 142 ms.
Regions run fewer instructions on both compilers, with the same page faults and simulated
cache misses. The time is in the counting loop, and stays there with every allocation of
the regions build put back on the heap (the generated C++ edited before g++ compiled it, by
a wrapper standing in for the compiler), with `generate` inlined or not, and under three
code alignments; the loop's `HashMap` and `String` code is the same text in both builds.
Built without LTO, the two are level. So it is how g++'s whole-program pass lays out `main`
when `main` holds a region; `perf` is locked on this machine, so what it does differently
is not known. T-0165 has the numbers.

## `ecs`: an ECS library and a battle on it, in Dazzle, C++ and Rust (T-0172; 2026-11-17)

A benchmark, a compiler fix it needed, and no language change. The user chose the design
the same day: a real ECS library, with a world that holds any component type and runs the
systems a game registers, rather than components written onto the world by hand as
`examples/ecs` does; and no ECS libraries from outside as reference points, since the
comparison is between languages, not libraries.

`tests/bench_programs/ecs` is the library in each language (`libs/ecs`, a module of its
own; `ecs.hpp`; `rust/src/ecs.rs`) and a battle of 600 units on it: sparse sets found by
the type's id, kept behind the language's handle to a base, queries that walk the smaller
storage and probe the other. Two systems are why it exists: `separate`, a query inside a
query over the same storages writing both units' velocities, and `fight`, which writes
another unit's health. Dazzle writes both directly and refuses a `despawn` inside either
loop (`DZ0413`); C++ allows both; Rust is written three ways, collecting the changes, index
loops with `get_disjoint_mut`, and `Cell` components. All five print the same checksum.
`tools/bench_programs.py` learned a third half: it builds a program's `rust/` crate with
cargo, times each binary, and holds it to the checksum; the Dazzle binary is now found by
its module's name, since `ecs`'s game is `battle` beside its library `ecs`.
`whole_program_benchmarks_agree_with_their_cpp_halves` checks the Rust half too.

**A `Box` of an abstract base.** The world keeps `List<Box<AnyStorage>>` with an abstract
`AnyStorage`, and `DZ0545` refused it as an abstract type by value, though §7.3 and §14.5
already say a `Box<UiElement>` of an abstract `UiElement` is the point. Now a `Box`'s
argument may be abstract (`lower_checked_type`), and an instance leaves out a constructor
taking an abstract value (`ctor_takes_abstract`), which C++ refuses to declare and nothing
can call. The check no longer looks inside type arguments either, which are checked where
they are written: `Box<List<Shape>>` was one mistake reported three times. Found on the
way: T-0238 (a `virtual` method with a body cannot promise what its overrides kill, for the
user) and T-0239 (a suggested `kills` clause names `Box`'s private `m_ptr`).

First run (`RESULTS.md`, load 1.2): Dazzle 281 ms on clang++ and 161 on g++, 1.35× and
1.41× C++ (208, 115); Rust 243 ms collecting, 243 with `Cell`s, 113 in index loops. Dazzle
on g++ is faster than the Rust versions that keep the nested queries, and 1.43× the index
loops; the gap to C++ is T-0240. The other programs are as they were.

New tests: `a_box_of_an_abstract_base_holds_a_derived_value` in `dz/tests/run.rs`, a case
in each of `typed/` and `typeerrors/`, and `ecs` in the benchmarks' agreement test.

## `ecs` from 1.35-1.41× to 1.14-1.09× C++: `[[noreturn]]`, and a query `get` can inline (T-0240; 2026-11-17)

Dazzle ran 1.33× the C++ half's instructions on clang++ and 1.45× on g++, so the gap was work
done. Found by editing the generated C++ through a wrapper standing in for the compiler, and
counting each change with callgrind:

- **`[[noreturn]]`** (compiler). A function whose body can never return, with no `return` in
  it and a last statement that never completes, is `[[noreturn]]` in C++ and ends saying it
  cannot be reached (`never_returns`, `noreturn_attr`). `List`'s `list_index_out_of_bounds`,
  which every failing index calls, was plain `void`, so after each check g++ assumed it had
  returned having changed any memory: `ecs` on g++ 911 M → 786 M instructions, 161 → 132 ms.
  clang++ works it out itself under LTO. A formatted panic is a lambda C++ does not know never
  returns, which is why such a body ends with `::dz::rt::unreachable`: without it clang++'s
  `-Winvalid-noreturn` (invariant 7, caught by the warning-clean tests). One cost: `astar` on
  g++ is 5% slower (327 → 345 ms) with 1.8% fewer instructions, a layout change that marking
  the functions `cold` does not undo.
- **A query whose `get` inlines** (the benchmark, all three halves). clang++ priced the
  query's `get` too high to inline: it branched on which storage the query walks, three
  checked reads each way, so every element was two calls with the iterator in memory. Now
  `seek` keeps the entity and its row in each storage, `get` is two reads, and `valid`
  compares with the walked storage's length, taken once. clang++ 280 → 212 ms.

`RESULTS.md` (load 1.1): `ecs` 214 ms on clang++ and 135 on g++, 1.14× and 1.09× C++ (188,
125); Rust 240 ms collecting or with `Cell`s, 112 in index loops. What is left is the bounds
checks. Forcing `seek` inline too made clang++ faster than C++, but `#[inline]` leaves the
choice to the C++ compiler (§12.8), and an attribute that forces it would be a language change.
Tried and not kept: `cold` on the failure path, `List::get` `#[inline]` with `row_of` written
with it, `#[inline]` on the query's methods (clang++ still declined).

New test: `a_function_that_never_returns_is_noreturn` in `dz/tests/run.rs`.

## `#[inline]` inlines every call (r137, D-0107), and `memmove` of a function pointer on Windows (2026-11-17)

**A language change, r137, the user's choice** ("#[inline] should behave like
#[inline(always)]"). In an optimised build a body written `#[inline]` is `DZ_INLINE`, the
runtime's always-inline (`inline __attribute__((always_inline))`, `__forceinline` on MSVC),
where it was `inline` and the C++ compiler's choice (`inline_keyword`). A debug build forces
nothing. A body that can reach itself through calls to `#[inline]` bodies stays `inline`
(`forced_inline`): C++ cannot inline a function into itself, and g++ makes forcing one an
error. Calls are followed by what they name, a method of an implementation by its name alone,
so a cycle can be seen where there is none, never missed. An `#[inline]` function that never
returns is `[[noreturn]] DZ_INLINE`, the attribute first.

With `std`'s own `#[inline]` functions forced, g++ ran `json` 5.9% fewer instructions and
`raytrace` 1.1%, `words` 3.4% more (`String`'s methods, inlined, made `generate` small
enough for g++ to inline into `main`) and `expr` 0.4% more; clang++, which already inlined
them, did not move. In time (`RESULTS.md`, load 1.1) `json` on g++ 215 → 211 ms and
`words` 143 → 145, the rest level. `ecs`'s library then marks its query and storage
methods `#[inline]`: 130 ms on clang++ and 127 on g++, 0.70× and 1.02× its C++ half, from
214 and 135. Every benchmark's release C++ compiles warning-free at `-O2` on both compilers.

**Windows.** The commit before this one failed CI on Windows only: `ecs`'s `List<fn(w: &mut
World) kills w>` shifts its elements with `memmove`, and `(void*)(::dz::rt::addr(x))` of a
function pointer is ambiguous for clang++ targeting MSVC, where a function pointer may also
become a `void*`, so `Addr<T>`'s `operator T&` was a second way there. `memcpy` and
`memmove` now take their arguments through `::dz::rt::bytes_of`, which reads an `Addr<T>` as
the `T*` it holds; reproduced with `clang++ --target=x86_64-pc-windows-msvc` on a file of its
own, three errors before and none after.

New test: `inline_forces_every_call_in_an_optimised_build` (a recursive and a mutually
recursive `#[inline]` pair, both compilers, both modes); `another_modules_inline_reaches_its_instances`
now expects `DZ_INLINE` for what is written `#[inline]`.

## An `Rc` and a `Weak` of an abstract base (T-0232; 2026-11-17)

Compiler work, no language change: §7.3 and §14.5 already say a handle to an abstract base is
what `virtual` is for. `Box<Shape>` was allowed for `ecs` (T-0172); `Rc<Shape>` and
`Weak<Shape>` now are too, written as a type or on a constructor call, `Weak<Shape>(&rc)`,
whose written arguments `solve_call` lowers. `Rc` needed monomorphization's help: its
constructor builds an `RcBlock<T>` holding the value, and `RcBlock<Shape>` cannot exist, so
`instantiate_type` keeps a constructor taking an abstract value in the instance without
walking it, codegen leaves it out (`ctor_takes_abstract`), and nothing only it uses is made.
Tested on both compilers, debug and release, under `--track-memory`:
`an_rc_of_an_abstract_base_holds_a_derived_value`, and a case in each of `typed/` and
`typeerrors/`.

## A field is built once, and a move runs no code of the program's (r149, D-0116; 2026-11-23)

Every field has a default member initialiser, and several places then assigned over it, so a
field's zero-argument constructor ran for nothing:

- **The move constructor** now builds each field, and its base, from the source in the
  member-initialiser list, then resets the source. A base that resets itself is no longer
  reset a second time by the derived type. A field may now be called `other`.
- **A struct literal** of a type whose defaults run code goes through a `fields_tag`
  constructor template, which takes a function per field and builds the value in place. An
  aggregate that leaves a field out ahead of a written one spells that default at the literal.
- **A union literal** whose defaults run code builds its payload in place, as a non-trivial
  union's already did.
- **A constructor's opening `field = value` statements** become initialisers, where the
  value is a literal, a parameter or a call of those, in declaration order, and does not run
  ahead of a later default that also has effects.

**The reset (the language change, §6.4).** It evaluated a field's declared default, so one
move of a struct with `name: String = String("long text")` allocated as much as building a
second value. It now writes a constant default and leaves anything else empty, through
`::dz::rt::leave_empty`, which also goes through arrays, tuples, optionals and results. A
plain type whose default runs code gets `empty_fields__`, since assigning it `T{}` would run
that code; a union of that kind keeps its variant.

Literals and constructors change only where a default runs code the program can see, so
every other type's C++ is as it was. **What is left:** a literal writing an *inherited* field
still builds that field's default first, since a derived member-initialiser list cannot name
it. `tests/run/field_init` pins all of this.

## `dz fmt` with no file formats the project (T-0287; 2026-12-02)

An agent following the guide ran `dz fmt` alone, as it runs `dz check`, and got the usage.
Now `dz fmt` and `dz fmt --check` with no file take the project in the current folder: the
`.dz` files its manifest's `sources` names, read through `dz_project::load_for` offline, so
formatting never fetches a dependency, and a dependency's files are left to it. With no
`dazzle.toml` there it says so. The guide, `dz new --agent`'s files and spec §17's command
list say it; `fmt_with_no_file_takes_the_project` pins it.

## A C backend, prototyped: `nbody` through TCC (T-0338, D-0145; 2026-12-02)

Step 0 measured what C could save: clang++ spends 41% of a module's compile in the front end,
so C through clang saves at most a third, while TCC compiles the sqlite amalgamation 23×
faster than clang `-O0 -g`, in a twentieth of the memory, into code as fast as clang `-O0`'s.
So the prototype was built for TCC.

`crates/dz_c` is a new emitter, not a fork of `dz_cpp`'s text: it lowers each body into a
small structure first (`ir.rs`: expressions with no effects but calls, and statements shaped
like the source), then prints it, so a Cranelift backend or an interpreter (D-0145) could read
the same structure. What C++ did for `dz_cpp` is done here: drops are statements at every exit,
a moved-from value is zeroed so drops run unconditionally, every owning temporary is named,
optionals, results, slices and arrays are a struct per type, a trait object is a pointer and a
table of small forwarding functions, signed arithmetic wraps through the unsigned type, and
division panics on zero. It is standard C11, with no GNU statement expressions, so MSVC can take
it later. Things the checker leaves implicit had to be found: every method's `self` is typed
as the value though it is always the object in place; `T` flows into `T?` with no node to say
so; a returned local is moved out because C++ would; `param_defaults` has no slot for `self`.

`dz build --backend c --cc clang|gcc|tcc` writes one `program.c` of everything reached from
`main` and compiles it. `nbody` prints the C++ build's checksum under all three. Clean builds:
222 ms for C++ with `std` cached (104 ms of it compiling), 159 ms for C through clang, 71 ms
through TCC, whose compile is 5.8 ms, 18× faster than the cached C++ one though it compiles
all of the `std` code the program uses. T-0338 has the table and what the prototype leaves out.

**Then `astar` and `roguelike_frames`.** What they needed, roughly in the order it was found:
statement temporaries kept as a stack with a mark per branch, so a temporary an `if`
condition made lives to the end of the statement and a `break` drops only the loop's own;
statics built lazily by a getter with a state byte, all from `main` in `std`-first,
dependency, declaration order, and dropped at exit in reverse (spec §7.7); a union's carried
variant as a member of the carried struct's type; evaluation order made explicit, since C
leaves arguments unordered and TCC and gcc go right to left (earlier arguments held in
locals when a later one calls, the receiver first, literal fields as written, a compound
assignment's value before its place); a derived pointer cast to its base's; `Hash`, `Eq` and
`Ord` on primitives through the C++ shim's own mixing, so a table iterates in the same order
under either backend; `error(...)` through a four-slot ring as C++'s, its arguments passed as
a small tagged array since C has no packs; the file natives in POSIX C; an enum's
`from_value`.

**Like for like.** The first measurement compiled 213 functions of the game module under C
against C++'s 696, because C emitted only what `main` reaches. Now each of the program's own
modules is emitted whole, as `dz_cpp` emits it, in the same layout (`<module>.c`,
`<module>.inst.c`, `dz_glue.c`, and a header of every prototype, sorted), and an object is
rebuilt only when its file, the headers or the command change. A one-function edit of
`roguelike_frames` then builds in 511 ms through clang (C++: 883 ms) and 263 ms through TCC,
whose compile is 14 ms; the rest is `dz`'s front end. Emitting whole modules found two
lowering bugs `roguelike_frames` had not reached (a cast of `xs[i]` cast the reference; a
`void` body ending in `f() or return` fell off the end) and five programs that no longer
compile, listed in T-0338. TCC's linker drops DWARF unless the link is given `-gdwarf` too.

## The C backend: 72 of the run programs (T-0341; 2026-12-02)

A script ran every `tests/run` program through `dz run --backend c --cc tcc` and sorted the
outcomes, refusals counted by reason, and the work followed the counts: 47 passed through
TCC at the start, 72 at the end, none lost on the way. `C_BACKEND_PROGRAMS` lists the 72;
the run test builds and runs them in 2.5 s through TCC and 3.9 s through clang.

A `for` now has one head per kind of subject (a range, an array or slice, an `Iterate`) and
one way of binding a pass, `bind_pass`, for every shape: a tuple taken apart, `indexed()`, a
consuming loop moving each element out and zeroing its place. A pass's bindings are a scope of
their own inside the loop's, which is what `break` and `continue` drop; before, the loop's
own scope held them and was popped unemitted, so an owned binding was never dropped. A
binding's `&` or `*` follows C's shapes, not Dazzle's: `&str`, `&[]T` and a trait object
are values in C, so only a pointer-shaped reference is taken or read through.

`or` and `if let` on a `Nullable` handle declare the guard as a local of the current scope;
an `if let` gets a scope of its own first, so the guard dies where it ends, as C++ gives it a
block. The `Rc` counts are plain integers, as the shim's are in a program that runs nothing
at once; the atomics are C11's `<stdatomic.h>` on a cast pointer, after TCC was found to lack
`__atomic_exchange_n` but to have the C11 functions, which GCC and Clang share. A trait
object's table now carries the object's size and alignment, for `Box`'s `dyn_sizeof`.

Bugs found by programs that newly built: a constructor's early `return` returned nothing,
and its normal end never dropped its locals and by-value parameters; `let x: T` took the
fields' defaults instead of running `T()`; `if let` on a place copied the optional, so a
binding by reference wrote the copy; one that took an owned value never dropped it; `+=` on
a reference field moved the pointer; `null` of an `Rc` was `NULL`, not a zeroed struct;
`T` into `T?` was skipped where `T` is itself optional; `memcpy` of a `&mut str` passed the
view, not its address.

Found and left in T-0341: C skips the drop of a moved-from value, which it zeroes, where C++
runs it on the value at its defaults (r149), so four programs print fewer `drop` lines.

## The C backend: 86 of the run programs (T-0341; 2026-12-02)

The same survey, continued: 86 programs print their `expected.txt` through TCC, and the run
test passes through TCC, clang and gcc.

A default argument that is not a literal is now a function of its own, `f__defaultN`: the
callee's body cloned with no parameters and the default as its root, requested like any
other body, so it is computed as the callee's instance would and types resolve the same way.
A trait method's defaults come from the trait where the implementation writes none, and an
argument left to its default before one passed by name (`DefaultArg`) finds its callee
through the call being lowered. `defer` is lowered once and kept by index; the scope's entry
for it is a mark in place of a drop function, so `end_scope` and `drop_scopes_from`, which
emit every drop, run it at every exit in order with the drops.

`error(...)` reads its spec as the C++ shim's `write_spec` does (width, zero fill after the
sign, `x`/`X`, `.N`), with a signed integer carrying its own width's bits for `{:x}`. The
remaining `std` natives are ported from the shim's POSIX half. A native returning an
optional names it by the struct tag the program gives it (`opt_str`, `opt_f64`), as `sl_u8`
is, so the two files' types are one type to C.

C's `case` takes only literals, and a `const` is a function in C, so a `switch` with a
`const` among its cases is a chain of comparisons, as one on text already was. A `break`
in an arm of a C `switch` left the `switch`, not the loop (`switching` printed 2, as C++ did
once); each loop now records how many C `switch`es were open around it and a `break` inside
one more is a `goto`. A `switch` with no `default` makes its last case the default, so a
value function made of one does not warn that it might return nothing.

A call of a `virtual` method through a reference was lowered as a call of the base's;
`generic_base` passed only because its one override returns the base's text. It is refused
now, until the C backend has a table per polymorphic struct.

## The C backend: `virtual` methods, 92 of the run programs (T-0341; 2026-12-02)

A polymorphic struct carries `dz_vt`, a pointer to its type's table, placed where the first
polymorphic struct of its chain begins its own fields: every struct after it in the chain
begins with the same fields, so the pointer is at the same place in each and a `Base*` read
from a `Derived` finds it. A table begins as `dz_ptable_head` does (size, alignment, the
exact type's drop) and then holds a slot per `virtual` method, the root's first, so a
derived type's table begins with its base's. A slot takes the object as `void*` and holds a
thunk that passes it on as the pointer the method takes, as trait objects' slots do, since
calling a function through a pointer of another type is undefined in C. A struct literal
and a type's default value set the pointer; a base's constructor value gives only its
fields to the derived one, so the pointer stays the derived type's.

A call through a reference or pointer to a struct, or through a method's `self` (typed as
the value, a pointer in C), reads the slot by the static type's table type. A polymorphic
struct's drop glue calls the table's, so a `^Base` holding a `Derived` drops what `Derived`
holds; the table's is the exact type's, which now also runs each base's `drop` after the
type's own and its own fields, as C++'s destructors do (before, a base's `drop` never ran
in C). A body-less `virtual` is no longer emitted. `Rc<Derived>` into `Rc<Base>`, and
`Weak` and `Box` likewise, is the same words reinterpreted, moved whole.

The C build now gives the compiler the include directories and defines of everything the
root reaches, and compiles the project's C libraries with the C compiler, by the C++ build's
recipes (`native::build_libraries`), into `build/c/obj/`.

The C run test showed one thing the survey could not: `shared_types` passes under TCC and
clang with warnings, and GCC 14 refuses it, because an imported C struct is a struct of the
C output's own rather than the header's. Left in T-0341.

## The C backend: a C header's own types, `uniform`, 97 of the run programs (T-0341; 2026-12-02)

An imported C struct is now the header's own type in the C output, by the header's own
name, never defined again: the importer records, in `Header::typedef_named`, which structs
are named by a typedef (`Vector2`, often an anonymous struct) rather than a tag (`struct
Thing`), so the C output can spell each. Before, it was a struct of the C output's own with
the header's layout, which GCC 14 refused to pass by pointer (`shared_types`) and nothing
could pass by value. A header struct's default value is all zero, as `{}` makes it in C;
a literal leaves the fields it does not name to C; an array member is viewed as the C
output's array type where Dazzle reads it as one. A header's constants, its enumerators and
macros, are written by their own names, cast to their C type where scalar (a macro is not
an lvalue). A call of a header function casts each argument to the parameter's own C
spelling, so a `^mut i8` reaches a `char *` without a signedness warning, and a
`printf`-like function takes the text behind a `"%s"`, so a `%` in it is printed.

`uniform` on numbers is the C++ shim's arithmetic: a float scales the top 53 bits into the
range and never returns its upper end; an integer takes the high half of `bits * span`,
which C builds from 32-bit halves because TCC has no 128-bit integer. The same seed gives
the same numbers under both backends (`random`, `sorting`, `breakout_sim`).

97 of 129 run programs pass through TCC, clang and gcc. The examples `box2d`, `breakout`,
`sokol` and `stb` now build through TCC, with `miniaudio`, `ownership`, `raylib`, `rgfw`
and `roguelike`.

## The C backend: threads, reflection, packs, 121 of the run programs (T-0341; 2026-12-02)

A `parallel { … }` block now runs its calls at once in the C output, as in the C++ one. The
runtime keeps a pool of worker threads, started on first use; each call is a job, a struct
holding its arguments typed as the callee takes them and a thunk that makes the call, and
the block waits for every job. Mutexes are a futex on Linux (`sched_yield` elsewhere);
`spawn`'s natives start, join and detach a thread; a `#[thread_local]` static is
`_Thread_local`, and each thread's are dropped as it ends, through a key's destructor, in
reverse order. The `Rc` counts and the atomics are C11 atomics in a program that runs
anything at once (`dz_check::runs_in_parallel`), plain integers otherwise.

`typeof` interns its type and returns its index; the table is built once, under
`pthread_once`, each row's sizes and offsets from `sizeof`, `_Alignof` and `offsetof`, so
they are the C compiler's own. Packs are expanded where they are used; a spread takes a
tuple's fields apart, moving out those that own something and resetting them; a function
with a pack parameter, as a value, is a wrapper taking the elements one by one.

A moved-from value is reset as D-0116 says rather than zeroed: a field whose default is a
constant goes back to it, one whose default runs code or that is move-only is emptied by its
own type's rule, a union keeps its variant where its default runs code, and a polymorphic
struct its table. A constructor's opening `field = value` statements build those fields,
whose defaults never run (T-0263), as the C++ output's member-initialiser list does.

A reference to a temporary made on a branch (`names.get(&2) or &String("none")`) was a
pointer into the branch's own C block. It is now declared at the statement's level, built on
the branch with a flag set, and dropped at the block's end only if the flag says it was
built.

A debug build checks what the C++ build checks: a `kills` clause that leaves out a tie the
function changes (a guard per tie, compared on every way out), with `check_trusted` the
blocks the elements own, and reading an `Error` whose slot in `error(...)`'s ring a newer
error took (T-0053). And the smaller refusals: `Enum::variants` and `name`; a method as a
value, which is its C function; a call through a reference to a trait object; a variadic
function as a value, its array argument viewed as the slice; an array literal of trait
objects, each element converted; a `for` over and an index into a pointer to an array; a
temporary array viewed as a slice, dropped as the statement ends.

121 of 129 run programs pass through TCC, clang and gcc. Four of the eight left out print
drops of the C++ output's own reset temporaries, which the C output does not make; the
other four compile C++. T-0341 lists both, and what is left outside `tests/run`.

## The C backend: 128 of the run programs, and whose drops are the language's (T-0341; 2026-12-02)

Four programs printed more `drop` lines through C++ than through C. Each extra one is a
value of the C++ output's own: a by-value parameter's copy that the ABI destroys after the
callee moved its parameter into a local (`take_ownership_of_params`), a struct literal's
temporary before it is converted to `T?`, and an optional moved from by `or`, which C++
keeps full with its payload emptied where §6.4 resets a `T?` to `none`. Each is reset, so
its `drop` prints the defaults. §6.5 and D-0143 say a moved-from binding is dropped once, at
its defaults; that is what C prints, the same through TCC, gcc and clang, so it is now
`expected.txt`. The C++ output's is kept beside it as `expected.cpp.txt`, read by the C++
backend's tests through `cpp_expected`, until T-0342 removes that backend.

The worker libraries of `atomics`, `mutex` and `thread_statics`, which made threads for the
test from outside Dazzle, were C++ (`std::thread`). They are C now, `pthread` on POSIX and
`CreateThread` on Windows, and both backends build them as they build any C library.

128 of 129 run programs pass through the C backend. The one left, `cppinterop`, imports a
C++ header's classes, overloads and templates, which D-0145 removes (T-0342).

## The C backend's speed: `parallel for` on the pool, `static`, and what C++ keeps in headers (T-0341; 2026-12-02)

Measured against the C++ build on `tests/bench_programs`, release, through gcc and clang,
the C build was 1.1 to 2.2 times slower, and `nbody` 6.8 times: its `parallel for` ran its
passes in order on one thread. The gap had four causes, each a place where the C++ output
gives its compiler more to work with.

`parallel for` runs on the pool. The body is lowered into a function of its own,
`(context, lo, hi)`, written before the function it came from; the context is an array of
pointers to the locals the body names that are declared outside it, each read in the pass
function as `*dz_cN`, a place, so a method can borrow it and an assignment write it. The
subject is evaluated once, in the outer function: a range's bounds, an array's or slice's
base and length, or the iterator a `ParallelIterate` cuts parts from. `dz_parallel_range`
cuts `0..count` into one range per core, as the C++ shim's `parallel_range` does, and an
`indexed()` count starts where its part does. `nbody` went from 6.8 to 1.00.

A function no other file names is `static`: the test is on the C text, a name another file
holds keeping it external, and one its own file never uses outside its definition left as
it was, so no `static` function goes unused and warns. That is what the C++ output does for
module-private functions, and what let clang inline `raytrace`'s `intersect` into
`closest`: 1.14 to 1.01.

`none` was a compound literal, `(opt_Hit){ false }`, which C zero-fills: 48 bytes per shape
a ray missed, the cost T-0222 found and removed in the C++ output. Each optional type now
has a `dz_none__` function that writes only the flag. `best = hit` into a `Hit?` writes the
payload in place and sets the flag, as the C++ output's `Opt::set` does.

Each file has `static inline` copies of what it calls that the C++ output keeps in headers:
`#[inline]` bodies, and in an optimised build generic instances, functions with a
parameter's default, and constructors that only store their parameters; and the glue's
per-type helpers (drop, default, copy, a trait table's entry), except one that keeps a
`static` or reads one of the glue's, which stays one. The bodies forced inline are the C++
output's (`forced_inline`, ported), behind a `DZ_INLINE` that forces only where the
compiler optimises. ThinLTO imported too little across files for `Formatter::string`, whose
reset and drop of a 664-byte value now fold away where it is called. Functions an inline
copy calls stay external, since the copy can land in any file.

The run test builds every program both ways now, debug and optimised, since an optimised
build lays its files out differently; the four whose output is a debug build's are left out
of the second half. All pass through TCC, gcc and clang. C time over C++ time, before and
after:

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc, before | 1.23 | 1.73 | 2.19 | 1.17 | 6.82 | 1.14 | 1.31 |
| gcc, now | 1.05 | 1.66 | 1.89 | 1.06 | 1.00 | 1.19 | 1.20 |
| clang, before | 1.25 | 1.29 | 1.65 | 1.08 | 6.87 | 1.14 | 1.45 |
| clang, now | 1.15 | 1.17 | 1.52 | 1.17 | 0.99 | 1.01 | 1.67 |

Most of what is left is memory placement, which the C++ build has and the C build does not:
with regions off in the C++ build, clang's `words` was 0.98. T-0341 lists the rest.

## The C backend's speed: memory placement, and three found with `perf` (T-0341; 2026-12-02)

Memory placement (spec §14.6) is ported to the C backend, from `dz_flow::placement` as
`dz_cpp` uses it. A region is a `ScopeArena` local. A result function takes its caller's
placement as a last parameter, `dz_result`, an `Allocator` trait object; function types,
trait tables' slots and their thunks carry it too when the type they return keeps an
allocator, and where a function's placement and its type's disagree, `fn_value` writes an
adapter that adds or drops it. A container's home places what is built into it; an owner's
arena field has a `dz_arena_<field>` slot beside it, made on first use, reset by `clear()`
and unmade by the drop. A placed copy calls the type's own `copy` with the placement, or
copies memberwise, each placed field through `dz_pcopy`. `DZ_REGIONS=0` or `regions =
false` turns it off, as for C++. clang's `expr` went from 1.17 to 1.03 and `frame` from
1.52 to 1.09.

Then three, each found with `perf record -e cycles:u` and the hot instructions:

- `words` read its keyword table, a module's constant array of literals, by copying it out
  at each read. Its function now gives the address of one `static const`, which each use
  reads through.
- A local a function returns was moved into a temporary, reset and dropped, which copied
  `frame`'s 664-byte `Formatter` twice per `format!`. It goes back as itself now, its drop
  left out of the `return`'s, where every `drop` in its type is `std`'s: D-0143 runs a
  program's own `drop` on the moved-from value, which `default_bodies` and
  `generic_methods` print (`Gen::drop_is_std_only`).
- `std`'s `String::push`: clang loaded a short string's heap pointer before testing which
  kind it was, 8 bytes over the byte the last `push` had stored, a store-forwarding stall
  per character. The C++ build compiled the same `std` code with a branch, since inlining
  left it a different shape; `__builtin_expect` on the test alone took `words` from 1.50
  to 0.98. Dazzle has no branch hint, so `push` has a fast path for a short string with
  room that never reads the pointer, which made the C++ build 7% faster too.

`dz_rt.c` defines `_DARWIN_C_SOURCE`, which macOS needs for `st_mtimespec` and
`_SC_NPROCESSORS_ONLN` beside `_POSIX_C_SOURCE`.

C time over C++ time, both with regions:

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc | 1.01 | 1.48 | 1.26 | 1.03 | 1.01 | 1.18 | 1.06 |
| clang | 1.10 | 1.01 | 1.09 | 1.14 | 1.00 | 1.00 | 1.01 |

T-0341 lists what is left: clang's `astar` and `generics`, the compiler's failure paths as
cold, large values returned through the caller's slot, gcc's `raytrace`.

## The C backend against what the C++ backend does for speed (T-0341; 2026-12-02)

Each speed fix `dz_cpp` records was checked against the C output, rather than one
benchmark's profile at a time: profiling `astar` found that a function that never returns
was a plain function in C where C++ declares it `[[noreturn]]` (T-0240), which no other
benchmark had shown. Three were missing and are ported: `DZ_NORETURN` on a function whose
body never returns (`List`'s bounds failures, so a checked index no longer reloads the list:
`astar`'s `List::swap` had eight times the instructions; clang `astar` 1.10 to 1.06,
`generics` 1.14 to 1.06); `or unreachable` inside `unsafe` assumed in an optimised build, as
spec §9.4 allows and C++ did; and a static of literals as a plain C global, set by C and read
directly, where every read called a getter that tested whether it was built (T-0166). Two
were ported, measured on all seven programs with gcc and clang, and taken out: a `let`
naming an `or`'s value in place (within 1%, the C compilers already drop the copy) and a
struct's field-by-field `==` as one `memcmp` (4% slower on `astar`). A `match` on a `bool`
no longer makes a `switch` gcc and clang warn about (`-Wswitch-bool`). T-0341 has the table
of each fix and what the C output does.

C time over C++ time:

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc | 0.98 | 1.48 | 1.27 | 1.02 | 1.01 | 1.16 | 1.06 |
| clang | 1.07 | 1.03 | 1.10 | 1.06 | 0.99 | 1.01 | 1.01 |

## The C backend: `!->` returns through pointers, and moved-from drops left out (T-0341; 2026-12-02)

gcc's `expr` (1.48) spent its time in the parser: `term`, `unary` and `expr` ran 268M
cycles against C++'s 126M. A `!->` function returned a result struct by value, built in the
callee, copied into the caller's slot, then the value copied out of it, and gcc read each
copy back in 16-byte loads over narrower stores, a store-forwarding stall each time. Now a
`!->` function or method is emitted in an out form, `bool f__o(args, T* dz_out, dz_Error*
dz_err)`: `let x = f() or return` passes `&x` and the caller's own `dz_err`, and `return
g() or return` its own `dz_out`, so a value is built where it goes and an error is passed
on where it is. An `or` is the only thing a program does with a fallible call (spec §9.7),
so nearly every call takes it; `f` stays as a wrapper returning the struct for a call
through a function pointer, a trait table or a task, emitted only where something names it.
Having every `return` write one named result, so gcc builds it in the caller's slot, was
tried first and was 13% slower.

The parser also reset a moved-from `lhs` and then dropped it, a call each time, since a
recursive type's drop is not inlined. A new pass (`moved.rs`) leaves out, within a block,
a drop of a local still holding its reset value when every `drop` in its type is `std`'s
(which frees nothing on a reset value, so nothing a program could see changes; D-0143 keeps
a program's own), and a reset nothing reads before the local is overwritten, returned past
or out of scope. `drop_is_std_only` now answers for a type that holds itself (`Expr` through
`Box<Expr>`), which it had given up on past a depth of 8.

Tried for the rest of gcc's `expr` (40M store-forwarding failures against C++'s 15M, from
union values gcc keeps in memory) and not kept: copying a `Token` variant by variant as a
C++ move does (20% slower copying out of the list, 1% faster storing in), the tag after the
payload (5% slower), a `case` payload read in place (no change).

C time over C++ time:

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc | 0.98 | 1.21 | 1.26 | 1.02 | 1.01 | 1.16 | 1.04 |
| clang | 1.06 | 0.95 | 1.08 | 1.06 | 1.01 | 1.01 | 1.02 |

## The C backend: large values built where they go (T-0341; 2026-12-02)

gcc's `frame` spent a fifth of its time on one 664-byte `Formatter` per `format!`:
`dz_default__std_Formatter()` zeroed and filled in its own `v`, returned it, and
`Formatter::string` copied it into its local and returned that, a `rep movsq` each time.
Three changes:

- A function or method returning more than 64 bytes (`Gen::approx_size`) is emitted as
  `void f__o(args, T* dz_out)`, as a `!->` one already was, with a wrapper `f` for
  pointers, trait tables and tasks. `let x = f()` passes `&x`, `return g()` its own
  `dz_out`. A body whose every `return` returns one local declared at its top builds that
  local in `*dz_out` (`nrv_local`): it is neither copied nor dropped there.
- A large struct's default has an in-place form, `dz_default__T__o(T*)`, used by `let x:
  T`, a constructor's `self` and a field that is itself one (`Gen::in_place_defaults`).
- `moved::elide_body` treats a function's end as where its by-value parameters go out of
  scope, so `submit(c)` moving `c` on into `push` no longer resets and drops it; and
  `drop_is_std_only` no longer refuses a type holding a `^mut Allocator`, which is never
  dropped through: until now no `String`, `List` or `HashMap` qualified for any of
  `moved.rs`'s removals.

The out form alone made `frame` 27% slower, since a smaller `Formatter::string` changed
gcc's inlining and `Renderer::submit`'s copies moved into `main`; with the other two it is
24% faster than before any of them (1555M cycles to 1178M, C++ about 1200M). By cycles
against the build before: `expr` on gcc 4% slower (the same union-copy stalls, landing
elsewhere), `frame` on clang 2% slower (its `memset` call now inlined), the rest within 2%
or better. Each of these was found only because one of the seven programs happened to use
the pattern; a sweep of the whole `tests/run` corpus would find the next ones.

C time over C++ time (a busy machine; a few hundredths are noise):

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc | 0.98 | 1.24 | 0.98 | 1.02 | 0.99 | 1.16 | 1.04 |
| clang | 1.06 | 0.95 | 1.12 | 1.05 | 1.00 | 1.00 | 1.01 |

## The C backend over every run program (T-0341; 2026-12-02)

The seven benchmarks find only what they happen to use, so `tools/c_sweep.py` builds every
program in `C_BACKEND_PROGRAMS` with both backends, optimised with the same compiler family,
and counts the instructions run inside `main` under callgrind: exact on a busy machine. It
also counts each binary's block copies and fills and compares what the two print. The first
gcc sweep was 1.04 of the C++ output's instructions over all 125 programs. It is now 0.96
over 128, and the geometric mean of the per-program ratios is 0.93. What it found:

- A static's getter, made in the glue, was a call at every read. The static and its state
  are now globals the header declares, and each file's getter calls out (`DZ_COLD`) only to
  build it. A constant static, a struct literal of literals included, is a plain global,
  `_Thread_local` when it is `#[thread_local]`: `RANDOM`, read four times a number.
- Floats were printed with `snprintf` at growing precision until `strtod` read them back.
  Now Burger and Dybvig's free-format algorithm on fixed-size integers, checked against
  `to_chars` on 100 million values, which also fixes a digit too many at powers of two.
- The C++ build's gcc inlining parameters (T-0190, T-0234) were never passed to the C build.
- Bit counts are the compiler's builtins, and `uniform`'s pick one 128-bit multiply, each
  with a portable form for TCC and MSVC.
- Text `==` was a three-way compare; it is now the lengths, then one `memcmp`.
- Every drop zeroed what it dropped, `Formatter`'s 600 bytes at each `println!`. A value
  over 64 bytes is now left raw, as `destroy` leaves it (spec §14.3); the run corpus under
  AddressSanitizer and UBSan finds no value dropped twice. A small one is still zeroed:
  left raw, `expr`'s tokens cost 8% more cycles in store-forwarding failures, which the
  seven benchmarks' timings caught after the sweep's instruction counts did not.
- An `if let` on an `Rc` place took and gave back a count for each element. The guard is
  now left out where `dz_flow::ties::unguarded` says nothing in its block kills the handle,
  as the C++ output already did: `parallel_rc` 1.60 to 0.99.
- A message that only fails, `panic!("… {}", x)`, is a cold function of its own, which
  keeps the small function around it inlinable (`HashMap::checked_full`).

Also found: `dz build .` fails on a fresh copy of a program with a CMake library (DZ0709),
where an absolute path builds; and gcc warned (`-Wattributes`, on by default) at the
`inline` the copier put on the cold getters, now left off a `DZ_COLD` function.

Left: the C `^Allocator` is two words where D-0103 makes it one (C++'s `ThinDyn`), so every
`String` is 40 bytes to 32 and every placed call's allocator two registers; and
`float_text` (2.7), `to_chars`' tables against exact bignums.

## The C backend's `^Allocator` is one word (T-0341; 2026-12-02)

D-0103 makes a `^mut Allocator` the object's address alone, its table kept in the object:
what lets a `String` be three words and every placed call's hidden allocator one register.
`dz_cpp` did it from the start (`ThinDyn`); the C backend's handle was the two words every
other trait object has, so its `String` was 40 bytes to 32, and the arena in
`homes_through_calls` and `transfers` copied a growing `List<String>` a fifth larger.

Now a struct that implements `Allocator` (only a plain one may, DZ0587) has a hidden first
field, `dz_vt`, as a polymorphic struct has (`poly.rs`). It is set wherever the struct is
made: its literal, its default, and a constant static's initialiser, where the table's
address is a constant the header declares (`std::HEAP`). A reset keeps it, so a moved-from
allocator still names its table. A call through the handle reads the table from the object
(`dyns.rs`, `handle_table`); `null` and the heap's placement are one word.

`transfers` went from 1.09 of the C++ output's instructions to 1.01, `homes_through_calls`
from 1.09 to 1.04. By cycles, gcc's `expr` is 3% faster and clang's `frame` 2%; nothing is
slower beyond noise. The C corpus passes on gcc, clang and TCC with warnings as errors.

## The C backend: union literals stored member by member, one-local returns in place (T-0341; 2026-12-02)

gcc's `expr` ran 1.21 of the C++ output's time, all of it in store-forwarding failures: 40M
against 15M. The largest share was the tokenizer's `token = Token::Operator{ op: c }`. C
zeroes whatever a compound literal leaves out, so gcc built the literal in a temporary with
`rep stos`, a 4-byte tag store and a 1-byte payload store, then copied it into `token` with
a 16-byte load across all three, which no store could forward. A union's literal stored to a
place, or passed by value, is now one store per member it names (`lower::union_stores`).
Nothing reads the rest: a union's drop, its copy out and a `switch` read the tag and that
variant, and nothing compares or hashes a union's bytes. gcc's `expr` runs 13% fewer cycles,
`frame` 1% fewer, and clang's `expr` 1% fewer.

gcc's `raytrace` (1.13) spent 40% of `Scene::closest` copying its `Hit?` out. A value over two
words is returned through memory anyway. gcc built `best` in its own frame, then copied it
to the caller in 16-byte loads that crossed the 1-byte `has` store. The out form, which
builds the returned local in the caller's place, applied only over 64 bytes. It now also
applies over 16 bytes when every `return` returns one local (`returned_local`): 5% fewer
cycles. Making every value over 16 bytes take the out form was 11% worse:
`intersect`'s literal came back through memory that its caller then read again.

That experiment also found a C error waiting for any program: the out form's wrapper called
its result `r`, which a parameter named `r` redeclared. It is `dz_r` now, and
`method_values` calls such a function through a value. Its `Wide{}` then found the next
one: a defaulted array, `(arr10_i64){ 0 }`, is a gcc `-Wall` warning (`-Wmissing-braces`,
since the array is a struct holding a C array). It is `{ { 0 } }` now.

Also found: a method that can fail, named as a value, has a function type that cannot. A
call through it is not fallible, and `or` on it is DZ0525, though a `fn(…) !-> T`
annotation is accepted. The spec has no fallible function type: T-0344 asks which way to go.

## The C backend: source locations as constants, and gcc's `main` marked hot (T-0341; 2026-12-02)

clang's `frame` ran 1.08 of the C++ output's time. A call that takes a source location (an
allocator's `alloc` and `free`, `List::push`, `String::new`) built it at each call as a
compound literal: four stores of 24 bytes on the stack, then the argument read back from
them. Each location is now a file's `static const dz_SourceLocation dz_l_<hash>`
(`Gen::location`, emitted with the file's strings), copied from read-only data. clang's
`frame` runs 12% fewer cycles, `expr` 3% and `astar` 2%.

The same change made gcc's `frame` 8% slower, though it ran fewer instructions. Its smaller
functions changed gcc's inlining: `Renderer::flush` went into `main`. gcc counts a function
called once, from C's `main`, as run once, and compiles what it guesses colder in it for
size. The loop that drops each frame's commands became `rep stos` where it had been two
vector stores. Marking `flush` `noinline` was slower still. Marking the program's `main`
`hot` (`DZ_HOT`, gcc only) took gcc's `frame` 1% under where it was before either change,
`expr` 4% and `raytrace` 1%. On clang `hot` helped nothing and cost `expr` 1%: clang has
no such rule. A game's main loop lives in that function, which is why it is marked rather
than worked around in `frame`.

C time over C++ time, after: gcc 0.99 / 1.03 / 0.85 / 1.01 / 0.98 / 1.04 / 1.00, clang 1.04 /
0.91 / 0.96 / 1.05 / 0.97 / 1.01 / 0.97 (astar, expr, frame, generics, nbody, raytrace,
words).

## The C backend: a value moved out leaves through a function (T-0341; 2026-12-02)

clang's `astar` ran 1.04 of the C++ output's time, all of it in `BinaryHeap::push`: 267M
cycles against 174M. Its sift-up swaps elements with `List::swap`, whose `move_out` the C
output wrote as `T held = m_data[i]`. clang kept `held` in a stack slot across the store to
`m_data[i]` that followed, then loaded it back to store it at `m_data[j]`. A C struct copy
is a `memcpy` to clang, and it did not take this one apart, even in a ten-line file of the
same swap, as C or as C++. The C++ output does not meet it because its `move_out` is a
function returning the value, which a 16-byte struct of integers does in two registers.
`move_out(x)` of a struct, union, tuple, optional or array is now a call of such a function,
`dz_move_out__T`, made per type with the other helpers (`Gen::move_out_fn`). clang's
`astar` runs 4% fewer cycles, even with the C++ output; every other program within 1% on
both compilers. gcc took the swap apart either way.

Tried on the way and not kept, each measured on all seven programs with both compilers:
`String::make_room` kept out of line (clang's `generics` 1% better, `frame` 2% worse); an
optional's flag after its payload, as the C++ output's `Opt` has it (13% fewer
store-forwarding failures in gcc's `raytrace`, cycles within noise); strict aliasing, which
both outputs turn off for what it defines (§10.6). T-0341 has what each found.

## The C backend: a `!->` function builds the local it returns in its caller's place (T-0341; 2026-12-02)

gcc's `expr` ran 1.03 of the C++ output's time, with 25M store-forwarding failures against
the C++ output's 16M. Sampling the failures themselves put most of them in `term` and `expr`:
`let mut lhs = self.unary() or return`, then at each operator `lhs = Expr::Binary{ … }`,
stored member by member (the 4-byte tag, the 1-byte operator, the two boxes), and at the end
`return lhs`, which the out form wrote as `*dz_out = lhs`: a copy in 16-byte loads across
those narrow stores. A value returned through memory already had its local built where the
caller wants it (`nrv_local`); a `!->` function, whose value always goes through `dz_out`,
did not, since every `or return` in it counted as a `return` of something else.

Now the `return` of an `or return`, and `return error(…)`, return the error, and a `!->` body
whose other `return`s all return one local builds it in `*dz_out`. That place holds the
value before the function knows whether it succeeds, so a failing path drops it there, and
a successful `return` keeps it. No caller reads its place after a failure: an `or` gives a
fresh local or temporary, and an `or`'s fallback is written there afterwards. `moved.rs`,
which leaves out the reset and the drop of a moved-from local nothing reads, takes
`*dz_out` too, but only where it is assigned again before anything reads it: past a `return`
the caller reads it. gcc's `expr` runs 6.5% fewer cycles, 7M fewer failures, and clang's
2%; the other programs within 0.5% on both compilers. `tests/run/fallible_returns` builds
a tree in such a function and fails at each depth, passed on and given a fallback.

Tried first and not kept: a tagged union's payload aligned to 16 bytes. It made gcc's
`expr` 3% faster through `Token`, whose 16-byte payload is then copied whole rather than
across a 16-and-8-byte copy, and `raytrace` 5% through `Material`; but `Expr` 7% slower
and `Shape` 1%, and clang 2% slower on both that helped gcc. Which part counted differed
too: for `Token` the payload's offset, for `Material` the struct's alignment. The tag after
the payload was worse on both.

## The C backend: `let x = f() or return` names the value in place (T-0341; 2026-12-02)

gcc's `raytrace` ran 1.04 of the C++ output's time. Sampling its store-forwarding failures
by instruction put the largest share in `trace`, at `let hit = self.closest(ray, 1000) or
return self.sky(ray.dir)`: the C output declared `hit`, then wrote `hit = t_1.value`, so
the 60-byte `Hit` came out of the optional `closest` returned in 16-byte loads across the
narrower stores `closest` had made, and was read from the copy. The C++ output's `let`
names the value where it is (T-0222); the port of that was measured at the time and was
within 1%, since gcc and clang removed the copy then.

Now a `let` whose initialiser is `f() or <leave>`, `f` returning an optional of a struct,
union, tuple or array with nothing to drop, and whose clause leaves (`return`, `break`,
`continue`, a panic), declares nothing: the local is named `t_1.value`
(`Lower::or_in_place`), which `is_lvalue` takes as the place it is, so a field read or a
`switch` on it reads it there. gcc's `raytrace` runs 0.7% fewer cycles with 13% fewer
store-forwarding failures, clang's 1.5%; the other programs within noise on both. A number
is copied in a register anyway, and in place it only moved gcc's `frame` about, so it is
left as it was. `tests/run/optionals` changes such a local in place in a loop that
`continue`s past the passes with none.

Tried with it and not kept: the call made straight into the temporary in its value out
form, rather than through the by-value wrapper that calls it. gcc's `raytrace` ran 1.5%
faster again, but clang's 2% slower, its profile putting the loss in `trace`.

## The C backend: warning-clean under `-Wall -Wextra`, and every example through gcc and clang (T-0341; 2026-12-03)

The C build now passes `-Wall -Wextra` to every compiler but TCC, as the C++ build does, and
the C run test fails on a C compiler's warning (invariant 7). Over `tests/run` the flags had
drawn about 1,900 warnings with gcc and as many with clang; there are none now, and none in
any example or in `tests/bench_programs`.

- **Unused parameters and locals**, nearly all of them: `std`'s allocators ignore their
  `align` and source location, a method may never read `self`, and the lowering leaves
  locals of its own unread (a `parallel for` pass loads a range's end it never uses). Each
  function's body is printed, and a parameter or local the C never names, or that Dazzle
  only writes, is marked `DZ_UNUSED` (`__attribute__((unused))`; nothing under MSVC, which
  warns of neither below `/W4`). It is decided on the C as it stands, not on Dazzle's uses,
  since `moved.rs` may have removed the one read (a by-value parameter's drop). The C++
  output's `[[maybe_unused]]` is the same idea from `local_uses` alone. An empty tuple, which
  a pack of no elements spreads into nothing, is marked too (`start_thread` of a function
  with no arguments), and the type table's field, variant and argument arrays.
- **`^T` is `T const*`**, as the importer reads C's `const T *` and as the C++ output spells
  it. A Dazzle function given to a C library as a callback must have the very type the
  library declares, and gcc 14 makes a mismatch an error: `box2d` and `sokol` (`void
  (*)(const sapp_event *, void *)`) and `miniaudio` (its `const void *` input) built only
  through TCC. They build through gcc and clang now. `^T` and `^mut T` mangle apart (`pc_`,
  `p_`), since an instance over one is now another C type than over the other. Where a
  `^T` becomes a reference, `p or …`, `if let &x = p`, `&p[0].value` and a method called
  through one, the lowering casts (`Lower::as_reference`, `through_read_only`).
- **A macro naming a function pointer** (`#define mini_shout mini_shout_ptr`, as a GL
  loader declares every function) is cast to Dazzle's type for it, as the C++ output does:
  its `char *` is Dazzle's `int8_t *`, which gcc calls a difference in signedness.

Found on the way:

- **A block as a number's receiver ran twice**: `unsafe { (value as ^f32)^ }.format(f)`
  in `json`. The number path lowered the receiver, found no operator or `num_call` for
  `format`, and fell through to the general call, which lowered it again. What it emitted
  is now taken back first. `tests/run/argorder` calls a program's own trait on `{ say(1) *
  8 }`, which printed its step twice.
- **`examples/ecs` stopped at a C error**: a pack folded into a variadic slice coerced each
  element from the `Expanded` node's type, not its own, so `entity_of(..pools.entity_if(…))`
  wrapped each `Key<Entity>?` as an optional again. Only with one element: with more, the
  counts differed and nothing was coerced. `tests/run/pack_patterns` folds optionals with
  one element and with two.
- **`or` on a `&T?` and on a `^cstr`**, seen only in `tests/workspace/typed`, are lowered:
  the first reads through the reference, the second tests for null. `tests/run/optionals`
  has both.

## The C backend: `ecs` and `json` at the C++ output's speed (T-0341; 2026-12-03)

The two benchmarks that first built under the C backend on 2026-12-02 ran 1.43 and 1.13 of
the C++ output's time on gcc. Measured with `perf stat` on user cycles (the kernel's
`perf_event_paranoid` of 2 allows that, and sampling, for a user's own processes), each
interleaved with the C++ build and the C build before the change:

- **`ecs`**: the time was in its maps' probes, `Key::eq`'s two compares and two branches.
  The C++ output compares a struct whose every field is compared whole (`compares_whole`),
  and that was not ported earlier because as a `memcmp` it made `astar` 4% slower: its
  points live in registers, and a `memcmp` wants them in memory. It is ported now in
  another spelling, which wins both ways: the fields, all one integer type, at most 64 bits
  together, packed into a `uint64_t` in their order, `(uint64_t)a->x | (uint64_t)a->y << 32`.
  gcc merges that into one 64-bit load where the struct is in memory and builds it with a
  shift where it is in registers (`Lower::compares_whole`). gcc's `ecs` 1.45 to 1.00,
  `astar` unchanged; with `^` and `|` field by field and one branch it was 1.12. clang's
  `ecs` ran the same instruction count before and after; its 1.05 is code layout.
- **`json`**: every number it parsed went through `strtod`, and every one it printed
  through Burger and Dybvig on bignums. Both now try a fast path first. To print, the value
  is scaled by 10^k, k up to 22, and the integers next to the rounded product tried until one
  divides back to the value (`dz_shortest_scaled`): a quotient of an integer up to 2^53 by
  an exact power of ten is correctly rounded (Clinger), so the first k that works gives the
  shortest digits. A float does the same in float arithmetic, up to 2^24 and 10^10. To
  parse, text of up to 19 significant digits whose integer and power of ten are both exact
  is one division or multiplication (`dz_parse_f64_fast`). A checker built from the emitted
  runtime compared both with `to_chars` and `strtod` on 200 million values, through gcc and
  through clang, and found no difference; nine short decimals in ten print by scaling, and
  eight in ten parse fast. gcc's `json` 1.14 to 0.91, clang's 1.17 to 0.93. `float_text`,
  whose values are the extremes, moved under 3%.

Every other benchmark is within a hundredth of where it was. `perf annotate` printed
nothing on this machine; a script over `perf report --sort sym,srcline` stood in for it.

## The C backend: a release rebuild compiles only what was edited (T-0341; 2026-12-03)

T-0341 said a one-line release rebuild of `ecs` was slow because every `.c` file shares
`dz_program.h`. Measured, that was not it: an edit to a body recompiled `battle.c` alone,
and an added function recompiled all five files in parallel in the same wall time. The time
was `battle.c` itself: 389 functions, 375 of them generic instances (`std::List`, `ecs`'s
storages and queries), each copied `static inline` into the file that calls it, as the C++
output compiles a template in each file that uses it. Every edit to `main.dz` compiled them
all again, and ThinLTO linked them again.

A release build now leaves each instance in its module's `.inst.c`, which an edit to a body
does not change, so its object is reused, and link-time optimisation inlines across files
what the copies made inlinable within one (`copied_body`'s `instances`, set for shipping
builds only). With an optimised `dz`, a body edit then a release rebuild of `ecs`: clang
0.82 s to 0.42 s (the C++ output 0.64 s), gcc 1.01 s to 0.81 s (1.34 s). A function added:
clang 0.83 s to 0.52 s (0.44 s).

It costs a release build little speed: every benchmark within 1% of its time with the
copies, but clang's `words` 3% and gcc's `ecs` and `astar` 2% slower, and clang's `frame`
and `json` 1% faster. That is the trade spec §16 already makes between a release build,
quick to rebuild, and a shipping build, which keeps the copies. Through TCC, which inlines
nothing, the rebuild is 0.11 s either way, and the program runs 7% faster without the copies.

## The C backend: each file declares what it names; two leftovers checked and dropped (T-0341; 2026-12-03)

`dz_program.h` held the types and every function's prototype, the trait tables' and the
statics' declarations, and every object's key hashes the header, so a function added to
one module recompiled every file. The header now holds the types alone; each `.c` file
declares the functions, tables and statics whose names it uses, in the header's order
(`declared_name`, `with_strings`). A declaration whose name cannot be read is in every
file, and a file missing one would be a C error, not a stale object, since a key is the
text compiled. A function added to `ecs`'s `main.dz` now recompiles `battle.c` alone: 0.42
s through clang, where it was 0.52 s, and the C++ output's 0.44 s. A type edit still
recompiles everything.

Two of T-0341's leftovers were checked and not done:

- **A large value passed by pointer** instead of copied into the argument area: in
  `frame`, where `submit(c: Command)` showed it, gcc and clang both inline `submit`, so no
  call and no copy is left to remove.
- **`restrict` on a `&mut` parameter**: T-0341 called a `&mut` exclusive, and spec §6 says
  otherwise. `&mut xs[i]` beside `&xs[j]` is allowed, so `f(&mut a, &a)` is a valid call,
  and a `restrict` there would let the C compiler reorder a write past a read of the same
  memory. Stopped before measuring.

## `ecs` against Rust: one branch out of `Query2`'s loop (T-0341; 2026-12-03)

Measured against its Rust half (`disjoint`, which indexes the storages by hand), the C
output of `ecs` ran 0.98 of Rust's time through gcc and 1.14 through clang, Rust's own
backend. All of it was in `separate`, a query inside a query: 45 instructions an inner
iteration against 34.5. The library's `Query2::seek` tested `scan_first` (which of its two
storages it walks, the smaller) at every row, and clang neither hoisted the test nor
unswitched the loop, at `-O2` or `-O3`. `seek` now tests it once and runs one of two loops:
clang 1.14 to 1.06 of Rust, gcc 0.98 to 0.96. The C++ output lost 2-3% by the same change.

Splitting the storage's type-independent half out as `Rows`, so that one loop walks either
storage, was worse (clang 1.30): the per-item choice of indices became two `cmov`s, and the
rows it walks lived on the stack. Left of clang's 6%: `Query2::get` bounds-checks both
values for every item, before the system's own test discards half the pairs, and
`-fno-strict-aliasing` has clang reload the lists' lengths after each store, which Rust's
`noalias` spares it (strict aliasing on: 4% fewer cycles, but spec §10.6 needs it off).

**A dangling array element, found by macOS CI.** Apple's clang warned `-Wdangling` on
`tests/run/statics`, which the C run test now fails on: `println!("{}", SIGNS[0])`, a
`const` array's element passed by reference, was `&statics__SIGNS().v[0]`, and in C the
array in a struct a call returns lives only to the end of the full expression, so the
format call read it after its lifetime. Debian's clang 19 and gcc 14 said nothing, and the
program printed the right thing. An array a call returns is now indexed from a temporary
(`Lower::index`).

## `nbody`: the pool's jobs start with AVX-512's upper registers zeroed (2026-12-03)

`nbody`, the parallel benchmark, ran 1.06-1.07 of the C++ output's time through clang and
1.09 through gcc, though its inner loop is the C++ one instruction for instruction, and run
on one thread the C output was 3% faster. The pool was not the cost: Dazzle's workers stay
from step to step, where the C++ and Rust halves start a thread per core each step, and with
small steps (64 bodies, 20,000 steps) the C output runs in a tenth of C++'s time.

The same instruction count took 3.6% more cycles. Tried and ruled out: loop alignment
(`-falign-loops` 1 to 64: no change), waking the workers (spinning before sleeping: worse;
one wake each, chained: no change), migrations (each worker pinned to a core: no change),
the slice read from the block thread's stack at each body (copied to a local: no change),
the bodies' cache lines (the sequential update skipped: no change), interrupts (the same on
every CPU), the floating-point control word, speculative store bypass, `vzeroupper`. Timing
each part by TSC found it: the block thread's part ran 13% slower than a worker's, uniformly
from its first slice to its last, and so did the worker on the same core's other hardware
thread; the step waited on both. Pinning the block thread to CPU 0, then to CPU 3, moved the
slow core with it. The same generated code started a thread per part, as C++ does, ran at
C++'s speed.

Zeroing zmm16 to zmm31 (`vpxord`) at the start of each job fixed it: 10.57 cycles a pair of
bodies to 10.11 (C++ 10.16), and the wall time from 1.07 of C++'s to 0.97 through clang, from
1.09 of g++'s to 0.97 through gcc. glibc's `memset` and `memcpy` use those registers on an
AVX-512 CPU, and the block thread had written all sixteen (all zero by then), a worker two or
three. The likely mechanism: a written register holds an entry of the physical register file
the core's two hardware threads share until a zeroing idiom frees it, and a context switch
frees them too, which a thread started per step gets and a block thread that is always last
to finish never does. The runtime asks once whether the CPU and system have AVX-512
(`__builtin_cpu_supports`), on x86-64 through GCC and Clang (`dz_pool_run` in
`crates/dz_c/src/runtime.rs`). The C++ output's pool, which T-0342 removes, is left as it is.
A single-threaded program's main thread has the same registers written: `nbody` on one
thread ran at 10.38 cycles a pair, and the C++ one at 10.66, against 10.10 zeroed.

## The benchmarks align every function and loop to 64 bytes (T-0346; 2026-12-03)

The battle's Dazzle half with clang ran at 1.07× the Rust version written as index loops in
one run and at 1.16× in the next, its two hot loops the same bytes in both: built through
`dz`, the runtime's change put them at 640 M cycles against 586 M without it, and built by
hand the other way round, 580 against 633. Where they land against the 64-byte fetch blocks
decided it.

To see which programs that touches, every half of every program was linked behind an
object of 0, 16, 32 or 48 bytes of code, which shifts all of the half's code by that much,
and built both plain and with every function and loop aligned to 64 bytes (the sweep's
script is not kept; T-0346 has the numbers). Only the battle's Dazzle half with clang moved
past the measurement's noise: 8.6% between its best placement and its worst, and 1.7%
aligned, between the two and nearer the best. No other half, C++ and Rust included, moved
by more than 2.3%, and aligning changed none of them by more than 1.6%, faster or slower.

So `tools/bench_programs.py` aligns every half's optimised build, the three languages alike
(`ALIGN_FLAGS`, `RUST_ALIGN`), and `--natural-layout` builds without it. clang's function
alignment is an IR attribute and outlives link-time optimisation, but its loop alignment is a
code generation option, and ThinLTO generates code at the link, so it goes to the linker's
plugin: `-Wl,-plugin-opt,-align-loops=64`, which clang's driver does not pass on from
`-falign-loops`. GCC keeps both per function. Rust takes LLVM's options through `-C
llvm-args`. GCC leaves its cold paths (`.cold`, a bounds check's failure) unaligned, which is
what they are split out for.

For the link, `dz build --backend c` now gives it `DZ_CFLAGS`, as the C++ build gives it
`DZ_CXXFLAGS` (a sanitizer needs it there too), and `DZ_LDFLAGS`, which go only to the link.
ThinLTO's cache keys on the optimisation level and the target, not on an option given through
the plugin, so the link keeps a cache folder for each set of those flags: otherwise code
generated without `-align-loops` would be reused with it.

`dz build` itself does not align: the padding made the battle's code 15% larger, which a large
program pays in instruction cache, for a steadier time rather than a shorter one.

## The C output on Windows, through clang and MSVC (T-0345; 2026-12-03)

`dz build --backend c` had never been tried on Windows, and the run test returned early
there. Now every program of `tests/run` prints its `expected.txt` through clang, `cl.exe`
and MinGW's gcc, debug and optimised, with no warning, and every example but `sdl3` builds
through clang and `cl.exe`. CI's `windows` row runs the test with `DZ_CC=clang`, the `msvc`
row with `DZ_CC=cl`. That was what kept T-0342 from removing the C++ backend.

**The runtime.** `dz_rt.c` was POSIX's: `FILE*` paths, `<dirent.h>`, `clock_gettime`,
`pthread`, a futex. Each native now has a Windows half, following the C++ runtime's own
(`#if defined(_WIN32)` in both): paths, `Process::args` and the environment through UTF-16
(`_wfsopen`, `FindFirstFileW`, `CommandLineToArgvW`, `GetEnvironmentVariableW`), a console
written with `WriteConsoleW` so it shows every character whatever its code page,
`_beginthreadex`, SRW locks (a `Mutex`'s word is one, zero when free, as before), the pool's
condition variables, the performance counter. A thread's `#[thread_local]` statics are
dropped by a fiber-local slot's callback, which Windows runs on the ending thread while its
`_Thread_local` storage is still there; not on the main thread, whose go at exit, which
`dz_process_start` now notes. The type table had filled itself through `pthread_once` in the
glue; that is `dz_run_once`, three states on an atomic, in the runtime. The AVX-512 zeroing
the pool's jobs start with is left out on Windows: `__builtin_cpu_supports` needs compiler-rt,
which an MSVC-style link does not bring, and the measurements behind it were glibc's.

`<stdatomic.h>` stays everywhere: `cl.exe` 19.38 compiles C11's atomics and `_Thread_local`
at `/W4` without a warning, given `/experimental:c11atomics`. Nothing needed an Interlocked
spelling, and the runtime already had MSVC's for the built-ins (the bit counts are counted in
parallel there, not `__popcnt64`, which MSVC emits without checking the CPU has it).

**The build.** `cbuild.rs` speaks `cl.exe`'s command line through `toolchain.rs`, as the C++
build does: `/std:c11 /experimental:c11atomics /utf-8 /W4`, its optimisation flags, `/Fo`,
`.obj`, `/GL` with `/LTCG`, its diagnostics read from standard output, and Visual Studio's
environment without a Developer Prompt. With no `--cc` or `DZ_CC`, the C compiler is the
first of `cc`, `clang` and `gcc` that runs, then Visual Studio's, as the C++ build looks for
its own; Windows rarely has a `cc`. clang targeting Windows links through `link.exe`, which
cannot read LLVM's objects, so a release build's link takes `-fuse-ld=lld` (LLVM ships
`lld-link`) and keeps its link-time optimisation, where the C++ build tries the link and
builds again without it (T-0183). Windows has no `m.lib`, so no `-lm`.

**The C.** `/W4` turned up five warnings. Three are about a correct program and are off,
each with its reason beside the flag: C4100 and C4189, an unreferenced parameter and local,
what `DZ_UNUSED` says to GCC and clang and MSVC's C has no way to say (its comment had
claimed MSVC did not warn of them below `/W4`); and C4702, unreachable code, off in the C++
build for the same reason. Two were fixed in the emitter instead:

- C4125, "decimal digit terminates octal escape sequence": `"\302\24714.5"`, `§` before a
  section number. Correct C, since an escape has at most three digits, but a reader could
  take it otherwise; the literal is now closed and opened again between the two
  (`"\247" "14.5"`).
- C4456, a local hiding another: `local_names` calls a body's second `t` `t_1`, which is the
  name `fresh` gave the first temporary. In `handles` the two were in nested blocks; in the
  same block it would have been a redefinition, and a temporary of the outer block used
  inside the inner one would have read the local. `fresh` now skips any name a local has.

raylib could not be fetched on the machine this was done on: its checkout's rename into the
cache fails with os error 32, through the C++ build alike, with git's automatic `gc` off, and
in a fresh cache folder. The three raylib examples were built from a checkout put in a cache
by hand. That is the fetch's, not the C output's, and is left for another look.

## The C build's parity, and each module's C its own (T-0342, T-0348; 2026-12-03)

The user's call: the C++ backend goes (T-0342), parity first, so no user sees a regression
at any step. What the C build lacked of the C++ build's:

- **`dz test` and `dz bench --backend c`.** `dz_c::emit` takes a `Mode`: a program leaves
  every `#[test]` and `#[bench]` out; a harness keeps its own kind and a `main` that lists
  them or runs the one named, a benchmark timed as the C++ harness times it.
  `cbuild::build` is the C build as a step, with the program's or a harness's output folder.
- **`blackbox`** had been passed through as it was, so `tests/bench` timed an empty loop at
  1 ns; the value now goes through memory and a barrier (`DZ_BLACKBOX`, `_ReadWriteBarrier`
  under MSVC, which has no inline assembly on x64).
- **The no-op build** answers from a stamp in 3 to 6 ms (`fresh::write_linked`), as T-0192's
  does for C++.
- **ThinLTO's cache on Windows**, which `lld-link` spells `/lldltocache:`: a one-line edit's
  release link of the 100-module project took 5.4 s without it, 0.39 s with.

Reusing unchanged modules was the C++ build's last advantage, and the C emitter could not
have it: it was written whole-program, so every module's C depended on every other. The
user chose the full redesign over a lighter port, in three steps. The first, T-0348, makes
each module's C a pure function of its own code, what it uses and the build's options: types
defined in each file that names them, closed over their definitions (`Types::section`), in
place of `dz_program.h`; `std` emitted whole; an instance in the `.inst.c` of the first
module, in a fixed order, whose code needs it; functions external, not made `static` by
whether another file named them, since every optimised build is link-time optimised; and
`parallel` jobs named after their function. A function-pointer `typedef` needs only the
declarations of the types it names, so it is ordered after their forward `typedef`s, not
their definitions; a trait object's handle got a forward `typedef` for it.

A body edit to one module of the 100-module project now changes that module's `.c` alone,
and a debug rebuild compiles one file (87 ms, from about 1.5 s). The benchmarks kept their
speed, every program within noise of the build before. `build/c` now loses the files of a
module deleted or renamed. Lowering only the modules an edit affects (T-0349) and sharing
`std`'s objects (T-0350) are tasks of their own.

## The C build lowers only the modules an edit can affect (T-0349; 2026-12-03)

The second of T-0348's three steps. Lowering now makes named **pieces** (`dz_c::Pieces`):
each function, with its module, whether it is an instance and whether files copy it, each
helper made per type, each trait table, native, type, string literal and source location.
The files are put together from pieces alone (`pieces::assemble`). A build that `reuse.rs`'s
selection says needs only some modules lowers those. It takes everything else from the last
build's pieces: what the kept modules' own functions reach, closed over the names their texts
name, but without a lowered module's own functions (`Pieces::kept`).

What only lowering knows of a module, and its callers' C reads, is its **facts**: each
function's out form, whether it takes a result placement, and the text of each one copied
into its callers. A lowered module whose facts differ from its record's has the kept modules
above it lowered too, after they are instantiated again. A program that reads the type table
is lowered whole. `request` asks for a module's own bodies only where the module is lowered.
A constant's value, a field's and a payload's default count as instances. A non-generic
type's `drop` and `copy` are always asked for, so no record lacks one.

The first build of the design wrote each module's record with the pieces its functions
reach, which came to 21 MB for the 100-module project, mostly the same instances many times.
The pieces are now one store beside the records (`reuse::Records::store`), 15 MB, the
program's whole output by name. Taking the kept pieces from it then cost 0.39 s, mostly
looking up each of two million identifiers in seven `BTreeMap`s and cloning what was kept. It
costs 65 ms now: the names are in one set, and the store is moved, not cloned.

Putting the files together cost 0.48 s. Each module's instances were rescanned for every
module that needed them, and each file's text was scanned again for its declarations,
copies and types. It costs 0.25 s now. Each instance's and copy's text is scanned once for
the names it holds, and each file's needs are a walk over those lists. `idents` scans bytes,
and `Types::section` takes its roots and each type's names found once (`TypeDeps`).

On the 100-module project, a one-line debug edit: 3.0 s before T-0349, now 1.53 s. Ownership
dropped from 0.46 s to 20 ms, instantiation from 0.26 s to 11 ms, and emitting C from 1.4 s
to 0.36 s, of which lowering is 11 ms. `DZ_INCREMENTAL=verify` lowers the whole program too
and fails on any file that differs. It held on leaf, middle and root edits there, and
through the files and modules added, deleted and renamed, in debug and release. The edit
corpus, `crates/dz/tests/incremental.rs`, now runs through C as well. It builds the clean
copy in the same folder, since a string literal's C name hashes its text and a panic's
location holds the source's full path. Every function body is what T-0348 wrote, so the
benchmarks run the same code. `std` now also defines its trait methods, since every module's
own functions are lowered.

What is left of the edit's 1.5 s is placement (0.24 s) and type checking (0.19 s), which
run on the whole program, then putting 200 files together, the compiler and the link.

## TCC ships with `dz` (T-0347; 2026-12-04)

A release now carries TinyCC in `lib/tcc/`, and a debug build through C takes it when no
compiler is named: `--cc`, then `DZ_CC`, then the bundled TCC, then the system's. An
optimised build never takes it. `dz` finds it beside its own executable, not on the `PATH`,
and gives it `-B` with its own folder, so it finds its headers wherever the archive was
unpacked. The user chose a program of its own over linking libtcc into `dz`: libtcc compiles
under one global lock, so one process compiles its files one at a time, and a crash in it
would end `dz`. A project TCC cannot build (a CMake library, C++ or Objective-C sources,
macOS frameworks) gets a note and the system's compiler.

`tools/release.py tcc` builds TinyCC's `mob` branch at a pinned commit; its last release,
0.9.27, is from 2017. On Linux, `configure` would bake in the multiarch folders of the
Ubuntu that builds the release, so it is given Fedora's `lib64` and Arch's `lib` as well. On
Windows MSVC builds it, and two things surfaced on the way. A `cmd` script named bare is not
found in the current folder on a machine with `NoDefaultCurrentDirectoryInExePath` set, so it
is run as `.\build-tcc.bat`. And TCC's Windows headers and `.def` files are Windows Server
2003's: no SRW locks, condition variables, `INIT_ONCE` or precise clock, and no `shell32.def`.
`tcc -impdef` writes complete `.def` files from the build machine's DLLs, and the runtime
declares the rest itself under `__TINYC__`.

TCC links Windows' own `msvcrt.dll`, the C library before the Universal CRT. It has no
`_ftelli64` (the runtime reads `fgetpos`'s 64-bit `fpos_t`) and no `nearbyint` (only a first
guess in the shortest float printing, now `floor(x + 0.5)`). Its `printf` rounded `{:.0}` of
2.5 to 3, where glibc and the Universal CRT print the exact value rounded half to even, 2;
and past 17 significant digits it prints zeros. So under TCC on Windows the runtime prints
`{:.N}` itself (`dz_exact_fixed`): a double is m·2^e, its fraction's k bits are f·5^k's k
decimal digits, all in base 10^9, then rounded half to even. Its first version overflowed an
810-character buffer padding 2^-1074's fraction to its 1074 digits; `float_text` now prints
that case, 2^60, 1e300 and the halves, and C through clang and TCC and the C++ output agree.

With those, every program of the C backend's list prints its `expected.txt` through the
bundled TCC on Windows, but `cmake`, whose debug build uses the system's compiler. CI's Linux
and Windows rows build TCC as the release does and run `the_bundled_tcc_builds_every_c_program`
last, taking the TCC away after so no other test runs with it. What is left: macOS, where
whether TCC's Mach-O output builds Dazzle is still to be found, so the release carries none;
a Linux machine without the C library's development files; and the whole promise, `dz run`
with no compiler installed, once C is the default (T-0342).

## The C build compiles `std` once per user (T-0350; 2026-12-04)

The last of T-0348's three steps. Four programs of `tests/run` wrote `std.c` and `std.inst.c`
byte for byte the same, and `dz_rt.c` in one of two forms, `DZ_PARALLEL` 0 or 1. So the
three are compiled once per user and shared, as the C++ build shares its `std` (T-0182), but
each object on its own: a folder of the cache per object, named for a hash of its text, the
runtime's header, the compiler file and the flags. A threaded and an unthreaded program then
share `std` and differ only in the runtime. The first version left the project's include
folders out of the compile, taking those four programs for all of them; `cinterop` showed
otherwise: every file, `std.c` too, includes the headers the program imports. So only a
program that imports no header of its own shares: the key cannot hold what such a header
says, and its `std.c`, naming the header, was never another program's anyway. The sources go
into the folder with the object and are compiled from there, so its debug information names
files that live as long as it does. Builds at once compile into a file beside the name and
rename it on, and the cache keeps 48 folders beyond those used in the last hour.

From clean, `allocators` spends 80 ms in the C compiler through clang where it spent 214 ms,
and 27 ms through TCC where it spent 66 ms.

## C is the default backend (T-0351; 2026-12-04)

The first step of leaving C++, the user's call: `dz build`, `run`, `test` and `bench` go
through C unless `--backend cpp` says otherwise, and `--cxx`, which names a C++ compiler,
says it too. The editor needed nothing: its Run is `dz run` and its F5 runs `dz build` and
debugs the executable it reports, now `build/c/bin/<name>`. On Windows a debug build through
the bundled TCC writes DWARF and no PDB, so the extension's choice of debugger falls to gdb,
which stopped at a `.dz` line and showed its locals.

Stepping into `std` found nothing: the C build's `#line`s named `<std>/collections/list.dz`,
which exists only inside `dz`. They name a copy in the cache now, `c/std-src-<hash>/`, written
once per `std`, as the C++ build's do, and a project's sources by absolute path.

The tests that are about the C++ backend (its `build/cpp`, stamps, reuse and compilers) name
`--backend cpp`; the examples and the feature matrix build as a user builds, through C. The
matrix had never run through C, and found a bug on its first run: a function returning a
field of a parameter it owns, `return r.n`, dropped `r` and then read the field. The value
returned was held in a temporary only when it was not "simple", and a field of a named place
counted as simple; it is now held whenever drops run before the `return`, but for a literal
and the local returned as it is.

## C++ libraries through generated C wrappers (T-0352, D-0146; 2026-12-05)

Deleting the C++ backend would have left `examples/sdl3`'s ImGui panel and
`tests/run/cppinterop` skipped. The user chose to build now what D-0145 had set aside: C++
headers are imported again, and the C output reaches them through `extern "C"` wrappers
that `dz` writes and compiles. The user decided four things. The whole header is wrapped,
so calling a function for the first time compiles nothing. A class is a C struct of the
same layout. `#[export]` is `#[export(c)]`. The proof is the ImGui panel. Spec §15.6 has
the design, and T-0352 has the mechanics and the limits.

- **Which header is C++** is decided by what it declares, and then checked: one that
  parses as C11 is C, whatever it declares under C++. That check came from the first run.
  libstdc++'s configuration makes `stdlib.h` declare `std::` names when read as C++, which
  had marked the libc module C++ and taken it out of every program's `#include`s.
- **The wrappers are cached per user,** like `std`'s objects (T-0350). The first build of
  ImGui compiles about 700 of them, 8.5 s on 16 cores. Every later build, of this project
  or any other through the same compiler and flags, compiles none: 1.7 s for the whole of
  `sdl3`. Only the wrappers the C names are linked, which keeps declarations such as ImGui's
  demo window, whose source the recipe leaves out, from needing a definition.
- **A wrapper that does not compile** is an error only when it is called. The first failure
  was ImGui's `TextV`: its `va_list` became `__va_list_tag`, which C++ does not declare.
  Keeping that out of every build would have meant knowing every type before compiling
  anything.
- **Classes with a destructor are move-only** (r188). Through C a copy is a copy of the
  bytes, so a copy constructor no longer makes such a class an ordinary value. valgrind
  showed what that rule is for. `List<Anchored>`'s `drop` skipped its elements, because the
  checker still called them trivially copyable, and leaked eight. `cpp_owned` now makes a
  type non-trivially-copyable and in need of a drop.
- **Mirrors and bit-fields.** A mirror holds the public fields at their offsets. A bit-field
  is written as the same declaration, with unnamed bit-fields of the same type for the
  gaps, and a storage unit is filled to its end before anything that starts past it. Then
  SysV's rule (a field packs into a unit's free bits, across types) and MSVC's (a run
  completes its unit) both give back C++'s layout. `cppinterop` writes bit-fields from
  Dazzle and has C++ sum them, through gcc and clang. A field the mirror cannot place, or
  one of a class kept on the heap that no byte holds, is refused naming T-0352. Before that
  change it reached the C compiler as a missing member.
- **Which compiler.** The wrappers and the link use the C compiler's own C++ driver. Where
  it has none, as TCC has none, they use the C++ compiler `dz` would choose (`--cxx`,
  `DZ_CXX`, `[build] cxx`, else the system's), and TCC still compiles the C. This path is
  not checked here, since this machine has no TCC.

## C is the only output: the C++ backend deleted (T-0342, r189; 2026-12-05)

With the wrappers in (T-0352), nothing needed `dz_cpp` any more, so it went. The user's rule
was "port before deleting", so whatever the C++ build had and the C build did not came
across first, and the tests moved to C before the crate was removed.

- **The tests found five C bugs.**
  - An enum's value-`switch` whose every arm returns fell off the end of the function as
    far as C could see (-Wreturn-type), because only a union's `switch` gets a `default:`.
    It is now followed by `dz_unreachable()`.
  - An empty loop was deleted by clang. C11 lets an optimiser assume that a loop with no
    effect ends, as C++ does. The fix is `-fno-finite-loops`, plus a compiler barrier,
    `DZ_LOOP_ALIVE()`, under MSVC, which has no such flag (`effects.rs`, copied from the
    C++ emitter).
  - `u16 * u16` overflowed the `int` that C computes it in. 8- and 16-bit arithmetic now
    goes through `uint32_t`.
  - The C build ignored the manifest's `[build] optimize`. A project that set `release`
    still got a debug build.
  - `--cxx` silently selected the C++ backend. That is how a test of the LTO fallback
    passed without testing anything.
- **Ported:**
  - the debug build's fast linker;
  - the memory of a toolchain that cannot link with LTO: a marker in the cache, keyed by
    the compiler, the LTO flag and the other flags, written when a link fails with LTO and
    then works without it;
  - the link-failure message, which names the missing symbol and says it is a library
    the program calls.
- **`[build] cc`**, which the user asked for. The C++ compiler is still needed for
  ImGui's sources and the wrappers, so `cxx` keeps that meaning and `cc` names the C
  compiler, in the manifest as on the command line.
- **Measured nothing new.** The benchmarks' C numbers are T-0341's. `bench_history.py`
  now keys a setup by backend, so the first C run recorded is not compared against the
  C++ ratios in `history.jsonl`.
- **What a program prints changed once.** For a moved-from union whose default runs no
  code, the C++ output kept the variant with its payload emptied and so ran that variant's
  `drop`. The C output resets the union to its default, as §6.4 says, and prints nothing.
  The row in §21 says so.
- **Left over, and since done.** MSVC never defines `__OPTIMIZE__`, so `DZ_INLINE` never
  became `__forceinline` under `cl.exe`, and `#[inline]` was a hint there. T-0353 fixed it
  (`m21-msvc.md`).

## The benchmarks measure the bundled TCC and every build's memory (2026-12-05)

The website's benchmarks page timed builds with clang and GCC only, so it showed debug
builds slower than they are for someone who installed Dazzle, whose `dz build` uses the
TCC it ships with (T-0347). The user asked for the page to be remade with the TCC and with
how much memory a build needs.

- **`tools/build_memory.py`** runs a build and samples every process under it every 10 ms
  through `/proc/<pid>/task/<tid>/children`, summing their proportional set sizes, so eight
  compilers mapping one library count it once (resident sets summed counted it eight times).
  It is never below the largest single process `wait4` reports. `Watch` does the same for
  the C++ half of the scale benchmark, which `bench_scale.py` drives itself as `make -j`.
- **`bench_programs.py`** builds each program a third way in debug, as `dz build` builds with
  no compiler named, and stops if the build stamp does not name the TCC beside `dz`. It
  records `tcc_build` and `tcc_rebuild` once a program, and `*_peak_kib` for every Dazzle,
  C++ and Rust build.
- **`bench_scale.py`** was still passing `--cxx` and reading `build/bin`, from the C++
  backend. It now builds with `--cc`, adds a copy of the project built by the TCC in debug,
  and reports each build's memory.
- **Measured, 100 modules, debug:** 3.2 s from clean with the TCC, 4.5 s with clang, where
  Rust takes 5.0 s as a crate per module and 2.8 s as one crate. After an edit Dazzle takes
  1.20 s, which is worse than 0.3's 0.81 s through C++: Dazzle's own phases are 1.08 s of it,
  and emitting the C is 458 ms of those, 1,562 ms from clean where the C++ emitter took
  690 ms. That is T-0403. The numbers are in `tests/bench_programs/SCALE.md`.

## Emitting C reads each function's words once (T-0403, first round; 2026-12-05)

At 100 modules, emitting the C was a third of a debug build, and 385 ms after a one-module
edit whose lowering takes 7 ms. Measured with callgrind (`perf` is not allowed here), most
of an edit's time was `pieces::assemble` and `Pieces::kept` scanning the store's megabytes
of C for identifiers again, once for every file, and looking each one up in SipHash maps and
`BTreeMap`s.

- **A function's words are found when it is lowered** (`FnPiece::words`: its identifiers,
  sorted, each once) and kept in the store as a fifth field. A store written before has four,
  and is read as no store, so that build lowers everything.
- **Fx hashing** (`crates/dz_c/src/fast.rs`) for the sets and maps asked per identifier;
  `Pieces::reach` looks each name up once, in a map that says which kinds of piece hold it.
- `types::sanitize` asks a `match` whether a name is a C keyword.

The median of three, the bundled TCC, one copy of the project: `emit C` from clean 1,104 to
996 ms, after a leaf edit 385 to 225 ms. The C is the same byte for byte, from clean and after
an edit. T-0403 stays open: assembling every file is still 120 ms of an edit, and lowering
720 ms of a clean build; its file says where each goes.

## Emitting C copies no body, and puts files together on every core (T-0403, done; 2026-12-06)

The second round, from a callgrind profile of a clean emit at 100 modules: a third of it was
`Body::clone`. A body was copied when it was asked for, twice (the `bodies` map and the
queue), and again each time a call looked up its callee's (`fn_body`, `member_body`,
`requested_body`, a call's defaults). They now hold a `BodyRef`: the checker's or an
instance's body borrowed for the emit's lifetime, or one made here (a field default's value)
behind an `Rc`. Then `moved::idents` decoding backwards through the text with `trim_end`
for every word, a SipHash map counting every identifier of every body, and struct
signatures cloned to read their fields.

Putting the files together on up to eight threads (`pieces::in_parallel`, in order) took a
leaf edit from 209 to 163 ms. Rewriting their `#line`s on threads in `cbuild` made it 187 ms,
most likely glibc freeing across threads, so that stays sequential; it now jumps from
directive to directive instead of trimming every line.

`emit C`, 100 modules, debug, the TCC: from clean 1,104 ms at the start of the task, 588 ms
now; after a leaf edit 385 ms, 165 ms now. The C is the same byte for byte, debug, release and
shipping. What an edit still spends, every file put together again, is T-0424.

**The benchmarks were slowing what they timed.** `build_memory.py` sampled each build's
memory every 10 ms while it was timed, and reading `/proc/<pid>/smaps_rollup` walks the
process's page tables under its memory map's lock: `dz` at 100 modules, allocating on several
threads, spent 50% longer in `emit C` (590 ms against 880) and its whole TCC build took 2.55 s
against 2.07. At 100 ms between samples it was still 6%. So `build_memory.run` takes
`watch=False`, and `bench_scale.py` and `bench_programs.py` time every build unwatched and take
its memory from one more build of each kind, watched. The small programs' builds were slowed
by 0.01 s at most, inside the page's rounding; the at-scale times were not. Measured again,
Dazzle alone (the user asked for no Rust builds, to save time): 2.07 s from clean with the TCC
and 0.84 s after an edit, where the page said 3.2 and 1.20; release 8.3 s and 1.41 s.

## `--help` after any command (T-0416, M20; 2026-12-06)

From the report of an agent that built an SDL2 + OpenGL game. `dz <command> --help`, or
`-h`, prints that command's lines of the usage and succeeds; `dz new --help` was an error
that printed all of it, and `dz lsp --help` started the server. The lines are taken from the
one usage text (`command_help`), so the two cannot disagree; a build command's adds that
`dz --help` has the modes and flags they share. `api`, `query` and `rename` keep their own
longer usage.

## `dz new .` no longer says `cd .` (T-0417, M20; 2026-12-06)

From the same report. A project made in the current folder is run from there, so the steps
`dz new` prints start at `dz run`; one made elsewhere still starts with `cd`.

## `dz api f32` lists `sin`, and `std` comes before a header (T-0414, M20; 2026-12-06)

From the same report. A built-in type's methods came only from `impl`s written in `std`; the
traits the language gives it with no `impl` (`Number`, `Integer`, `Float`, `Eq`, `Ord`,
`Hash`) are now asked of the checker (`dz_check::language_implements`, over the rule bounds
already use) and their methods listed. The operator traits are left out, since an operator
is written as one. `Float`'s methods have doc comments saying in words what they compute, so
`tangent` finds `tan`.

`dz api search` puts a declaration named the word before one whose name only contains it,
and of two that fit as well, `std`'s or the project's before a header's: `sin` is
`Float::sin` before GL's `GL_SINGLE_*`, and `lerp` is `Float::lerp` before a header's `lerp`.

## `dz api search` and `dz doc search` show what says the most words (T-0415, M20; 2026-12-06)

From the same report. Both searches found nothing unless one declaration or section said
every word. `dz api search` now weighs each word by how it fits: a whole name, then one of
the name's words (`as_secs_f32` is `as`, `secs`, `f32`), then part of it, then the path, then
the signature or comment; a declaration that says more of the words comes first. A word also
stands for its usual short or long form and its singular (`seconds` for `secs`,
`crates/dz/src/words.rs`). When nothing says every word, `dz api search` and `dz doc search`
show those that say the most, and say so; when nothing says any, they say that.

## DZ0593 says any function fits a `#[main_thread] fn` type (T-0411, M20; 2026-12-06)

From the same report: the diagnostic was right, and its help pointed away from the short
answer. DZ0593 (`#[main_thread]` that nothing needs) now notes that any function fits a
`#[main_thread] fn` type, so the mark is not needed to pass the function where one is
wanted. The agent had marked glad's loader to fit that type, read DZ0593 as a catch-22, and
wrote it in C. Said on every DZ0593 but an entry point's: whether the function is used as a
value is not known when its own body is checked.

## DZ0517 on a `&str` field offers `const &str` (T-0412, M20; 2026-12-06)

From the same report. DZ0517 on a field of type `&str` now leads with `const &str`, which a
field may hold (spec §5.3), and offers the edit; a `String` or a `view struct` comes second.
Offered, not certain: a field given text that is not static would then be refused at that
value. A field of any other view type keeps the help it had.

## A C enum's variant against an integer names its constant (T-0413, M20; 2026-12-06)

From the same report. DZ0514 and DZ0501 on a C enum's variant against an integer name the
untyped constant the unscoped enumerator also is, `sdl::SDL_QUIT` for
`sdl::SDL_EventType::SDL_QUIT` (spec §15.2), and `dz fix` writes it; the help said only "cast
one side", so the agent cast at every comparison. The written path is read from the source,
so the one helper (`c_enumerator_constant`) serves a comparison and `expect`, which has only
a span.

## The primer, the guide and the README say the output is C (T-0419, M20; 2026-12-06)

The primer, which `dz doc` serves and an agent reads first, still said 0.3's story: the output
C++17, C libraries only, and "no CMake". It now says `dz` compiles to C, imports C++ headers
through generated C wrappers (D-0146), and builds a library from its sources or its own CMake
(D-0090), with SDL's recipe beside raylib's. The agent guide and the README said "no CMake" too;
the README's 0.4 paragraph now says C output is done. On the website only `why-dazzle` was
stale.

## Habits from Rust and C++ named, with the Dazzle spelling (T-0059, M20; 2026-12-06)

An agent, or a person, writes what Rust and C++ taught them: `Result<T, E>`, `x?`, `match`,
`try`/`catch`, `use`, `#include`, `nullptr`, `auto`, `Foo::new()`, `p->x`, `a ^ b`. Each got a
diagnostic that said what the parser or resolver could not read ("expected end of statement,
found `?`"), `try` four of them. Each is now named where it was reported, with no new code:
the message says whose habit it is and the help what Dazzle writes. Where the Dazzle spelling
is a respelling, the fix is certain and `dz fix` makes it: `auto` to `let`, `?` to `or return`,
`->` to `.`, `^` to `^^`, `None` to `none`; `Vec` to `List` is offered only, since it may have
meant a `Vec3`. The parser reads the respelled form after reporting, so `p->x` is a field
access and `a ^ b` a xor, and nothing else is said about the line; `match` and `try` are
skipped whole, one diagnostic each.

Two details. `?` keeps the lexer from writing a terminator after it (§2.2, for `T?` at a line's
end), so the statement's end after `x?` is read from the source text
(`line_ends_after_current`); without it the next line was swallowed. And `^` after a value is
a dereference, so it is read as xor only when an operand follows it directly (`seed ^ 3`,
`a ^ b`): `p^ - 1` and `p^(x)` are still what they were. The resolver's habits are said only
for a name nothing in scope declares, so a program's own `Result` is untouched. A Rust closure
is T-0425, since closures were being built at the same time (T-0259).

## The shipped documents' examples are checked (T-0067, M20; 2026-12-06)

T-0067 was "doc tests": `///` examples compiled and run by `dz test`. The user's call was that
a program's documentation comments are its own business, so it became a check of what `dz`
ships, in the compiler's own suite: `crates/dz/tests/doc_examples.rs` reads every ` ```dz `
block of the agent's guide, the spec and `std`'s `///` comments. The primer's were already
held by `primer.rs` (T-0064), more tightly: whole programs, checked and formatted.

Outside the primer almost nothing is a whole program, so a block is held to what it can be: a
program with `fn main` checks, unless it names raylib or elides with `…`; anything else must
parse, as a file of declarations or as a function's statements, with `…` filled in (a line of
it dropped, `{ … }` an empty body, anywhere else a name). The primer's `error=DZ…` fence works
here too. A block that is notation, not code, the spec's tables of type spellings and its
two-column layouts among them, is fenced ` ```dz sketch `: still highlighted on the site, as
Expressive Code takes the word for metadata, and skipped. 21 of the spec's 160 blocks are.

It found three examples that were wrong, now fixed: §9.1 returned `^p` for a reference, §7.6's
`TraitPtr` separated fields with a comma, and §7.6's `Allocator` impl was older than `std`'s.
Two more show what the compiler refuses, `or { ignore; return }` and `own rl::Texture2D`, and
which side is right is the user's call (T-0433); they are sketches until then.

## `ignore` in a block clause, and an error dropped unsaid (T-0433, r208; 2026-12-06)

The docs check (T-0067) found §9.5's `or { ignore; return }` refused by the parser, though
D-0019 had kept the form on 2026-11-30. What it buys turned on a trap found while asking: in a
`!->` function `or { return }` returns success and drops the error, where `or return` passes
it on, and nothing warned. The user chose to keep `ignore` and warn, so the bare form is what
silences the warning. `ignore` parses as a statement anywhere (the parser never bails, and a
misplaced one is better named than refused as an expression), and the checker holds it to an
`or` clause through a stack of the clauses being checked, `OrBlock`, which a closure sets
aside since its `return` leaves itself. A `return` marks the innermost clause. The statement
leaves no HIR behind, as it does nothing. Nothing in `std`, the examples or the corpora wrote
`or { return }` on a fallible call; `dz explain DZ0529`'s right example did, printing
"failed" and returning, and now binds the error.

## A constant array viewed as a slice points at one object (T-0438, M15; 2026-12-06)

The ECS query's `walked: &[]Entity = NO_ENTITIES`, with `NO_ENTITIES` an empty constant
array, checked and then failed in C, twice over. An empty constant array was built afresh
at each use, where a non-empty one of literals was already one static object whose
function gives its address, so nothing could be sliced; it is a static object now, since
a `[0]T` has the one element C needs. And a field's default returned the array where the
field is a slice; the checker gives that default the field's type to return, so its own
function makes the slice while the constant is still the static object, rather than the
struct literal viewing a copy that is gone at the end of its statement.

## The ECS query over a pack as fast as query2 (T-0436, M15; 2026-12-06)

T-0301 left the general query at 1.35x `query2`'s time. Measured as the benchmark builds
it, aligned, it ran 1.49x the instructions with the same cache misses: work, not stalls.
Which storage a query walks is chosen once, when it starts, and every row tested it through
each storage's `walks` flag; `query2` made the same choice outside its loop, by hand. With
the choice fixed in the generated C by hand, gcc ran the battle in 0.78x `query2`'s time.

So the query keeps the walked storage's entities as a slice and loops to its length, which
lets the C compiler drop the check of `walked[row]`; that needed an empty constant slice,
which the compiler could not build (T-0438). And gcc gets `-funswitch-loops` in an
optimised build, which it runs only at `-O3` where clang unswitches at `-O2`: the battle
went from 150 to 103 ms with gcc, and no other benchmark program moved by 1%. Against
`query2` as it was: gcc 0.97-0.98x, clang 1.02-1.03x, the rest on clang being the checked
read, level with an unchecked one inside `unsafe`.

## The agent eval, by hand (T-0252; 2026-12-06)

The user chose runs by hand over the sandbox: a sandboxed run needs a token and costs money
each time, and no run had been made in a week. `tools/agent_eval.py` lost the sandbox, the
proxy and its relay, and `run` (from 770 lines to 416). What is left reads a session as
Claude Code saves it, as well as the `stream-json` it read before: the model is on each
message, and the time is the first event to the last, since a saved session has no result
event. A subagent's events, marked `isSidechain`, are not the agent's turns.

`prompt NAME` prints the message to send, the request with the URL before it, so a hand run
says no more than the sandbox said. `record NAME SESSION FOLDER` judges the folder with a
`dz` on this machine (check, build, test, then the program on the request's files) and adds
a line to `history.jsonl`; `--note` says what a run by hand leaves unsealed. The requests
lost `allow`, which only the network cut needed. C compiler errors replace C++ ones, and
`.c` files are matched, since the backend is C.

The judging is tested with a stand-in `dz` whose build is a shell word count, which the
sandbox never could be without an agent. Next is the user's first run: the paddle request.

## The profiler: `--profile` times every function (T-0510, M14, r234; 2026-12-09)

The first piece of the profiler the user designed (T-0442): `dz run --profile`, `dz build
--profile` and `dz test --profile` build a program that times itself and writes a report as
it ends, so a person or an agent finds where the time went with no tool but `dz`.

**How.** `dz_c`'s lowering (`Lower::function`) puts `dz_prof_enter(&site)` first in a timed
body and `dz_prof_exit()` before every `return` and at the end (`time_body`); a returned
value is computed into a temporary first, so what it calls is the function's time. Each
function has a static site, its Dazzle name, file and line, given an id the first time it
runs. The runtime's half is in `dz_rt.h` and `dz_rt.c` behind `#if DZ_PROFILE`, which the
profiled build's header defines with the report's path: a table per thread, indexed by the
site's id, of calls, own and total time and how many calls are on the stack, so a recursion
counts its total once; a stack of frames, each adding its time to its caller's children.
The clock is the cycle counter (`rdtsc`, `cntvct_el0`), converted to nanoseconds against
the monotonic clock over the run. At exit, and at every panic before it aborts (`dz_abort`),
the tables are added up and written as JSON; `dz` writes the text beside it
(`crates/dz/src/profile.rs`), merging a generic's instances, and `dz test` adds up its
tests' runs, each told its own file through `DZ_PROFILE_OUT`. The profiled build's C goes in
`build/c/profile/`, so it never stands in for the plain build's pieces.

**What it costs, measured on `json`** (137 ms plain, release, clang): timing every function
took it to 723 ms, 47.6 million timed calls at about 12 ns each, and ranked its whitespace
skipper first, a function the C compiler inlines everywhere. So a body of under 40 HIR
expressions is not timed, nor an `#[inline]` one: its time is its caller's, as it is in the
program the profile stands for. 40 is where callgrind, on the plain build, stopped finding
`json`'s functions inlined: `skip_space` (35), `expect` (28), `List::push` (34) were gone,
`number` (70), `value` (94), `Writer::write` (127) were functions of their own. That took
`json` to 245 ms and 11.7 million calls. The program's `main` and each `#[test]` are timed
whatever their size, so a run's total is theirs.

**Correcting for the timing.** As the report is written, the profiler times a call that
does nothing, a thousand times over under one that is timed, and the least of eight tries is
what a call costs its caller outside the two reads of the clock; every caller's time leaves
it out, by the timed calls each function made, which the tables count. It was measured as
the program started at first, before the processor had raised its clock: the cost came out
between 7 and 25 ns from run to run of the same program, and at 18 ns `json`'s functions
added up to 30 ms of its 137. Measured at the end it is 6.8 ns on every run, and they add
up to 164. What it costs between the two reads stays in:
measured the same way and taken out too, `json`'s functions added up to 74 ms of the real
137, and `Parser::string`, 11% in callgrind, fell to 2%. With the caller's cost alone they
add up to 166 ms and rank as callgrind ranks the plain build (`Writer::write`, `main`,
`value`, `string`, `object`, `generate`). The text report's percentages are of the run less
the timing's measured cost, which it also prints.

**Peak memory** on Linux is `VmHWM`, not `getrusage`'s `ru_maxrss`, which Linux keeps
across `exec`: a program `dz run` started reported `dz`'s own 77 MiB.

Every `tests/run` program built with `--profile`, debug and release, with clang and gcc,
prints its `expected.txt` and compiles warning-clean; `crates/dz/tests/profile.rs` pins the
report's shape, the panic's report, and that a plain build's C has none of it. `words`'
profile names its hash map's `find_by` and its sort's `compare_bytes`, as expected.

That test failed on CI's Windows row, clang against MSVC's runtime: the report was opened
with `getenv` and `fopen`, which that runtime deprecates, so the C warned. On Windows it now
reads `DZ_PROFILE_OUT` through `dz_native_process_env` and opens the file with `_wfsopen`
in UTF-16, as the file natives do, which also opens a path outside ASCII.

## Small functions copied into their callers without `#[inline]` (T-0523, M15; 2026-12-09)

An ECS written outside the repository (T-0525) ran its physics 1.27x slower until every query
and storage method was marked `#[inline]`; the benchmark's ECS library marks them all, so no
benchmark saw it. With those marks removed, `tests/bench_programs/ecs` took 1.59x (clang) and
1.41x (gcc) the time.

**What.** An optimised build now copies a small function or method, fewer than 40
expressions as written (`lower::small_body`, the profiler's "untimed" rule), `inline` into
each file that calls it, as it copied `#[inline]` ones and, in a shipping build, every
instance: 1.06x and 1.10x. `std`'s non-generic functions are left to link-time optimisation:
copied, `i32`'s formatting was inlined into `game_frames`' `collide` and its hot loop ran 9%
more instructions. Spec §16.1 and §12.8 say so. The suite is level (0.97-1.04x, clang); a
one-line edit's rebuild is too, but for `ecs`'s, 0.59 to 0.89 s. T-0523 has the numbers and
the shapes tried.

## `ecs_frames`: the ECS as its README teaches it, benchmarked (T-0524, M15; 2026-12-09)

Four costs an ECS written outside the repository met were in no benchmark, because each
benchmark avoided the shape that meets them (T-0525). `tests/bench_programs/ecs_frames`
has that shape: a copy of `ecs`'s library with no `#[inline]` and systems stored as
`fn(w: &mut World) kills w lends w`; one system runs three others in a `parallel` block, each
given only its query, which puts the world on the heap (T-0521); and a 1.2 MB snapshot made
fresh each frame and stored in the world, replacing the last (T-0522). 60,000 units, 200
frames. The C++ half includes `ecs`'s header and uses `std::thread`; the Rust half copies
`ecs`'s library, since the suite builds its crate where no path reaches the other, and uses
`std::thread::scope`. One unrecorded run here: 0.71x C++'s time with clang++, 0.90x Rust's.

## `ecs_frames` held against its own hand-tuned form (T-0536, M15; 2026-12-10)

The suite never saw what an ECS outside it met (T-0525, T-0521, T-0522): `ecs_frames` had the
shape but was judged against C++ and Rust halves that make a fresh list each frame as it did,
and so paid what its heap paid; its page faults were printed and never judged; and its world
was always lent, so a world in a region that never ends was in no benchmark. The program now
has four forms, chosen by two more arguments that its default leaves as it was: the snapshot
`fresh` or `kept` (refilled in place, as a program tuned by hand and every Goose program
does), and the world `lent` to a `parallel` block or used `alone`. `tools/bench_ecs_frames.py`
runs all four on the heap, with regions, and by an older `dz`, and reports what `fresh`
costs over `kept` in time and page faults a frame, marking past 1.10 or 100. On Windows the
`dz` from before T-0522 and T-0521 paid 1.22x (lent) and 1.31x (alone) with about 300 faults
a frame more; today's is 1.03x and 0.99x with 2.


## Coloured diagnostics through a pipe (T-0606, M9; 2026-12-12)

The website records `dz check`'s errors through a pipe and shows them in colour, but `dz` has
coloured only a terminal since `816b15c7`, so the errors recorded after it were plain. `dz` now
follows the common conventions: `CLICOLOR_FORCE` colours a pipe, as ANSI codes on Windows too,
and `NO_COLOR` turns colour off and wins. The capture script sets `CLICOLOR_FORCE`.

## A release link is slower by what the region stack adds, accepted (T-0484; 2026-12-14)

A clean release build's link is 64 ms slower than 0.4's on `nbody` and `frame` (163 → 227 ms,
192 → 255 ms, clang 19), with every other phase level. The link command is the same; what it
is given grew: `std.o`'s bitcode 175 → 231 KB, and each program links 33 more functions. The
LTO plugin's time trace (`-Wl,-plugin-opt,time-trace=<file>`) puts the growth in `std.o`'s
optimisation, 98 → 161 ms, and inside it in the region stack of T-0476 to T-0482
(`ScopeArena::release`, `alloc_slow`, `take_big_spare`, `alloc_slot`, `ScopePool::drop`, …):
about 70 ms against 22 ms for 0.4's arenas. Those functions stay out of line, so a release
link optimises them once more, as it does every module. The user accepted it as the region
stack's cost; keeping its slow paths out of link-time optimisation, or a ThinLTO cache shared
between builds, are recorded in the task should release builds' time come to matter.

## An edit's emit C a quarter faster; the files it did not change left alone (T-0424; 2026-12-14)

After a leaf edit at 100 modules, `emit C` went from 199 to 149 ms (median of five). The
largest part was writing: every file was given its `#line` renames again and compared with
the one on disk. `cbuild::write` now keeps, in `build/c/obj/dz/files`, each `.c` file's key
(SipHash of its text before the renames, and of the renames) and the size and time it had
once written, and leaves a file whose key and stamp are the last build's alone: of 206
files, the edited module's two are written. The rest is smaller: the pieces store read with
one copy per field, `kept` dropping what is unreached in place instead of rebuilding every
map, a helper's words found when it is made and stored, as a function's are, and
`with_embedded_lines` searching for `#` rather than for `"#line "`. The C is the same byte
for byte, held by the edit corpus. What is left, about 130 ms, is the whole program's each
build: reading the store, `kept`, and putting every file together in memory. Making that
per edit is a design, written in the task, which stays open.

## An edit puts only its texts into the files: emit C 149 to 12 ms (T-0424; 2026-12-14)

A second edit to the same module now emits C in 12 ms at 100 modules (149 before; the
build, 0.79 to 0.63 s). Most edits are inside bodies. They leave every piece's name and
shape as they were, and change only texts: a body, a literal's bytes, a location's value.
`assemble` decides what goes in which file from shapes alone, so such an edit's files are
the last build's with those texts replaced. A build that puts the files together records,
in `modules-<key>/layout`, where each lowered piece's text went, with what that is
conditional on: the lowered modules, a hash of the rest of `assemble`'s inputs, the renames,
and each file's stamp. The next build checks those and the shapes, and then finds each old
text exactly once in each of its files and puts the new one there. Reading the store,
`kept` and `assemble` are not done at all. A store is only safe to reuse this way once it
is closed (`kept` keeps all of it), which the first edit after a whole build is not, so
that build takes the slow way and records it. The store is split, so a fast build rewrites
only the pieces it lowered. `DZ_INCREMENTAL=verify` puts the files together as well and
compares, and the edit corpus has second-edit scenarios that say whether the fast way must
run. An edit that moves lines changes location names and takes the slow way, and above a
generic item it also lowers far more than its module: T-0650.

Two follow-ups the first CI run found. `Written::keys` hashed the files on threads, which
WASI has not, so `dz c` trapped in the WebAssembly build; it hashes on one there, as
`dz_c`'s `in_parallel` does. And the fast way is not taken on Windows, for a reason not
yet known, so `DZ_INCREMENTAL=verify` now says why the files are put together whole when a
layout is there; the fast way also declines a layout with a file other than C and the
runtime header, which it would have written empty.

The reason, found the same day, was in the edit corpus, not the build. `bench_scale.py`
writes CRLF on Windows and the corpus wrote every file it edited back as LF, so a one-line
edit changed every line ending: the module's interface and the templates read as changed,
the build after it compiled every module, and the fast way began one build later than the
scenario expects. An edit now keeps its file's line endings, so on Windows the corpus's
other scenarios also test an edit of one line rather than of a whole file.

## A line that moves above a generic no longer redoes every module: 2.04 to 0.83 s (T-0650; 2026-12-14)

A line added to a body at 100 modules took 2.04 s where a constant's edit takes 0.81: it
placed, checked and lowered every module. Three causes, each fixed. The hash of every generic
body's placement held its sites' spans, so every module read as changed; it leaves them out
now. `Records::plan` placed every body once any interface changed; an interface is now three
hashes, and a plan needs only the `declared` one, without lines, to match. And a moved line
reached every module above: it now does so only for what may reach any C (a macro, a `#if`
among a type's members). The lines of what is lowered into instances (generic items, traits,
default arguments, field defaults, a type's constants) reach only the modules whose own
functions reach that module's instances in the last build's pieces (`Pieces::cites`, one walk
by strongly connected components, done only when such a line moved).

A location constant is named by its C function and its place there, no longer by its line, so
a line that moves the locations below it changes texts alone and the next build puts only
those into the files: a comment line's edit takes 0.71 s, its emit C 16 ms instead of 636. A
generic's instances no longer share their locations: 10% more constants in the roguelike, C
0.3% larger. A whole build's instructions are as they were (16.339 G before, 16.346 G after);
the naming's 0.6% is given back by the rest. Measured on Linux only; the numbers are in the
task.

## The spec's samples carry what they claim, and it is checked (T-0608; 2026-12-15)

`doc_examples` checked that a sample compiled, not what it said. The spec said a line was an
error in 37 comments, in three spellings, 17 of them with no code, and none was checked. Now
a claim has one form, `// error[DZ0501]: why`, and a sample that makes one is checked by
`dz check` as a whole: that code at that line, and no other error, so a line marked `fine`
is held too. A sample that is statements after declarations is checked with the statements
in a function opened and closed on their own lines, so every line keeps its number. A
program can also claim a panic at a line (`// panics`) or its output (a `text output` block),
and is run. A comment that begins `error` in any other form fails the test.

Fifteen samples used names they never declared or elided a body; each was completed with
the fewest lines that make it whole (a `struct World`, a `let mut names`). The codes filled in
were each checked against what the comment says. Two things found on the way: a spec sample
claimed DZ0517 for a struct the test had taken into a function, where a declaration is
dropped with no error (T-0667); and `fn take` first, then statements, needed the latest
split, not the earliest. The test takes about 25 s, one `dz check` per claiming sample.

## CI holds gcc and clang to -Werror on the generated C (T-0607; 2026-12-15)

Invariant 7 was enforced on msvc alone (`/WX`); the gcc and clang rows printed warnings and
passed, which is how T-0568 and T-0578 reached `master`. Every row now gives `-Werror` in
`DZ_CFLAGS`, the sanitizer job too, through `asan_flags`; the bundled-TCC step clears it.
`DZ_CFLAGS` reaches the generated C and the link only, not an example's C libraries. The
whole `dz` suite passed here with it on gcc 14 and `run.rs` and the sanitizers on clang 19;
Apple clang and clang on Windows are first held by CI.

## A new task takes a number no branch or worktree has (2026-12-15)

`track.py new` took one more than the largest number in its own checkout, so on 2026-12-15
two sessions in their own worktrees both filed T-0658 and T-0659, and one had to renumber.
It now also reads the numbers on every local and remote branch (`git ls-tree`, nothing checked
out) and in every worktree's folder on disk, so an uncommitted task file in another session's
folder counts too. A number filed on another machine and not pushed is still unseen.

`dz fmt` keeps a file's `\r\n` line endings, and a raw string's lines as written (T-0711).
raylib's binding, checked out on Windows with `\r\n`, was 19 files `dz fmt --check` called
unformatted, since the printer writes `\n`; a file whose every line ends in `\r\n` now gets
them back. The test for it found the formatter indenting a multi-line raw string's later
lines with the statement around it, a different string: while formatting, a raw string's
line breaks are a private-use character, put back once every line is indented.

## Each header looked up once a build, not once a stamp (T-0756; 2026-12-20)

A game over the sdl2 and imgui bindings took 45 s for every build that changed anything, on
Windows, 38.8 s of it deciding that nothing in "C libraries" needed compiling. The four
libraries' imports make 2,858 wrapper units, each with a stamp listing the ~229 headers its
unit read, nearly all the same 929; checked stamp by stamp that was 655,000 `stat`s, at 72 µs
each under that machine's antivirus. T-0186 had said "a file read once per build would do
too"; with one stamp per C++ declaration it was the cost. `native::Lookups` now looks each
file up once for a pass over many stamps, and `wrap::build` checks all its units at once on
every core (`all_up_to_date`). Here, on `examples/imgui`, "C libraries" went from 636 ms to
70 ms after a one-line edit; not yet measured on Windows, where it should go furthest.

## A C++ library's wrappers are keyed by the flags its header was read with (T-0757; 2026-12-20)

`dz build` in a project and `dz build <its absolute path>`, which VS Code's F5 runs, wrapped
all 2,858 units of four C++ libraries again, about 9 minutes on Windows. A recipe's folders
were spelt from the manifest's path as given, and every library's key carried the root's
folders through `ws.cpp_flags(ws.root)`. Now `cpp_flags` spells folders absolute, and each
library's wrappers are compiled and keyed by the flags its header was read with, kept on
`Foreign`: so also two projects over one binding share its wrappers, as T-0352 meant.

The same day macOS CI found a third spelling: its temporary folder is a symbolic link
(`/var` to `/private/var`), and the working folder comes back resolved, so a project named
from inside and by its path were still two keys. The include folders are now resolved
(`canonicalize`, Windows' `\\?\C:\` taken off), and the test builds through a link on
every Unix.

## Libraries built for C to link (T-0083; 2026-12-21)

`output = "static-lib"` and `"shared-lib"` were parsed and read by nothing. Now `dz build`
makes the library and its header, spec §15.5, and `#[export]` is an attribute that does
something.

- **The checker decides what crosses** (`dz_check/src/export.rs`): each exported signature is
  held to the types C can spell, and `crossing` closes over what those types reach, so `dz_c`
  can leave the owner arena out of every struct C may hold (T-0602). What is refused is what
  can be allowed later without breaking a program.
- **An exported function is a wrapper**, not a renamed function: Dazzle's own calls still go to
  the mangled one, and the wrapper is where the "called before the init" check is. It forwards
  with everything it is handed placed on the heap. The wrappers, the init and the shutdown are
  in `dz_glue.c`, in place of `main` (`dz_c/src/header.rs`).
- **The header spells Dazzle's layout out in names of its own**, `engine_World` where the
  generated C says `app_World`'s mangled form, since the generated headers hold the runtime and
  every type of `std`. A field whose type has no name in C is an anonymous struct in place.
  `tests/library/c/main.c` compares `sizeof` on both sides.
- **The check is on in a debug build, and in an optimised one under `DZ_CHECK_MEMORY`**, which
  is what "a checking build" already meant to the runtime.
- **The runtime in a library** starts without what belongs to a program: no signal handlers, no
  arguments, no change of folder, and no `atexit` for the pool, whose workers the shutdown
  stops, since a DLL's `atexit` runs when its threads are already gone.
- The objects are built with `-fPIC` for a library, and hidden but for the exports in a shared
  one. A static library is not built with link-time optimisation, whose objects only one
  compiler could link. A library's build is not reused whole from a record as a program's edit
  is; its objects are.

## Where a check's time goes (T-0775; 2026-12-22)

Asked whether lexing and parsing allocate too much, a profile said they are 4% of a check and
ownership 65%. Two causes, both of work done again: Windows' allocator under a compiler that
clones small values all the time, answered by mimalloc, and the ties check resolving the same
signature at every question about a call, answered by keeping a call's signature and its
canonical paths for the walk. `Known` keys a path by its address and keeps only paths of the
signature it is stored in, since any other could be freed and its address used again.

A `perf` for Windows needs an administrator, so the profile came from a thread in `dz` that
stopped the main one every 0.7 ms and read its stack with `RtlVirtualUnwind`, the addresses
named afterwards by `llvm-symbolizer`. It was 60 lines and is not kept.

## `check.rs` by topic (T-0776; 2026-12-22)

15,794 lines became 24 files under `check/` and a `check.rs` with `Body`, its scopes and the list
of them. A script moved the items, so what was compared afterwards was the whole of the old
file's lines against the new ones', and then what the two compilers say and write for the whole
corpus. The files that are left, and the functions inside them, are T-0777; what the phases
after the checker work out again for themselves is T-0778.

## Each library a DLL, and TCC for the rest (T-0779, r310; 2026-12-22)

TCC's objects are ELF, which no Windows linker reads, so a project with a CMake or C++ library was
built by clang or MSVC throughout. A DLL is what both read. `crates/dz/src/dlls.rs` reads the
symbols of the libraries' objects and archives, decides which share a DLL, links those that are not
current, and writes TCC a `.def` for each. A one-line edit of a game over SDL 2, ImGui, glad and
stb_image went from 6.7 s to between 2.2 and 2.5 s; what is left is mostly checking that nothing changed
(T-0758).

- **One DLL a library** is the user's rule, so that one shipped built (T-0766) is used as it is.
  Two share one only where they must: when one uses the other's C++ (a `?` name) or its variables,
  or each calls the other. SDL is its own; ImGui, its backends and its wrappers are one.
- **A DLL's variables** need `dllimport`, which a library's header does not say, and TCC refuses to
  hear it in a second declaration. `dz_dlls.h`, included after the headers, declares the pointer
  the loader fills in, `__imp_x`, and defines `x` as what it points at. It works through a macro
  that names the variable, glad's way.
- **Memory.** TCC links `msvcrt.dll`, whose heap is its own, and the DLLs the Universal CRT, whose
  heap is the process's; freeing across the two ended the program with no message. The program's
  `malloc` and `free` are now ours, over the process's heap. A `FILE*` cannot be mended so.
- **Bit-fields.** TCC packs them as GCC does on Linux; MSVC and clang on Windows do not put two
  types of different sizes in one unit. `-mms-bitfields` makes them agree, but for a `bool` beside
  an 8-bit field, which TCC kept apart: `tcc_bitfields` in `tools/release.py` changes that line of
  the TCC it builds, the first change to its source. Thirty struct shapes were compared, and
  seventeen passed by value, returned and given to a callback, between a clang DLL and TCC.
- **Alignment.** TCC aligns a function's stack to 16 bytes whatever a type asks, so a program
  that holds a type aligned to more is built by the system's compiler (`over_aligned`).
  `cpphazards` printed `aligned 16` for `aligned 0` until then.
- **The wrappers' two calls back**, `dz_cpp_anchor` and `dz_panic_cpp`, go through pointers the
  program hands each DLL before `main`.
- **When it cannot be done** (those types, a header TCC refuses, a library that calls the program, a link
  that fails), `dz` builds all of it with the system's compiler, as before, and says why. A marker in
  `build/c/obj/dlls/` keeps the next build from trying again, by recipes, `dz` and TCC. MinGW is
  left out: its C runtime may be either of Windows' two.

SDL's headers include `intrin.h`, which no program had under the shipped TCC: `tools/release.py`
mends it, and `__debugbreak`, whose instruction TCC's assembler did not read.

## Fetched libraries in the project (T-0782, r311; 2026-12-22)

A git source was checked out into the per-user cache, shared by every project: 769 MB on the user's
PC, of libraries nothing used any more too, and nowhere a person reading a binding would look. It
is `build/deps/<repository>-<commit>/` of the project now, beside the CMake builds and objects
that were there already. `crates/dz_project/src/fetch.rs` is all of it but what follows.

- **The folder's name** has 12 digits of the commit and nothing of the URL. The commit is the hash
  of what is there, so two URLs that serve one commit serve the same files; and Windows' tools
  stop at 260 characters, which a project's path, a 40-digit commit and raylib's longest file, 114,
  come too near.
- **Known by its path** still (T-0758), so a build does not read SDL's tree to see it is the same:
  any `build/deps/<name>-<12 digits>` is a checkout, whichever project it is in. The files are
  made read-only as they are put there, so an editor refuses the edit nothing would notice.
- **A binding opened in the editor** is a project itself, in a checkout: it reads the ones beside
  it (`deps_dir`), as nothing would fetch into its own `build/`.
- **A project's `**/*.dz`** goes into `build/deps/` and took a library's sources for its own:
  `glob_entries` leaves them out, by every caller, the build stamp too.
- **The C++ wrappers stay per user** until they are quick to compile (T-0765), and stay shared:
  their folder's key had ImGui's include folder in it, now a different one in each project, so it
  takes the path from the checkout on. Their stamps no longer list a checkout's headers, whose
  commit the key names: deleting the project that compiled them would have made every other
  compile them again.
- **`dz fix` wrote into a checkout**, one every project shared until now, since it asked only
  whether a file was on the disk; it would have failed on a read-only one. It leaves them as they
  are, as `dz rename` does, and what it did not fix there it counts as left.

The old `git/` folder is not read, nor deleted: r311 says where it is.

## The audit of 2026-12-22, filed (T-0784 to T-0894, D-0178 to D-0193)

An audit of everything at `7667dfba` is `docs/audit-2026-12-22.md`: a program for each fault, its
cause in the code and what to do. Each entry has a task, which holds its state; the document stays
as it was written. What it proposes for the language is a decision each, open.

Its three scripts are in `tools/` and `docs/testing.md` says how to run them: `fuzz_place.py`,
`matrix.py` and `drop_ledger.dz`. They ran on Linux alone. On Windows a stopped program is ended
with `taskkill`, AddressSanitizer's DLL is put on the `PATH`, and leaks are not asked for, which
would end every program at once. There, the first four entries fail as the audit says, the ledger
gives its 26 wrong of 168, and the matrix finds AUD-04 and AUD-38.

## A shadowed local's C name (T-0789; 2026-12-22)

C has one name for a thing in a body where Dazzle may have several, so the second `v` is `v_1`. It
was given without looking whether the program had a `v_1` of its own, and then the inner block's
reads of that one read the shadowing `v`. The names a body writes are collected first now.

## Each Dazzle name has a C name of its own (T-0790; 2026-12-22)

`crates/dz_c/src/names.rs` now makes every name in the C, by rules a name can be read back
through: a part of a name that could be taken for a joint between two is marked, `_0u` for an
underscore, and an ordinary name is written as before. Its tests build over 200,000 names and break
each rule in turn to see the tests notice. If two functions ever do meet, `Gen::already` reports it
(`DZ0801`) where one used to run in the other's place.

Found on the way: a C struct with a field `free` or `abs` did not build; `impl Tr for &[]i32` beside
one for `&mut []i32` ran one body for both; and a *method* called `drop`, which `DZ0221` says never
runs when the value dies, did run then wherever the value had other parts to drop.
`tests/run/parallel_results` relied on that, and now writes `impl Drop`.

## A wrapper of a C++ header that changed (T-0823; 2026-12-22)

A wrapper's object is named for its text, which only includes the header, so an edited header gives
the same name. `run` kept whatever object had that name, for another build may be linking it, and
stamped it as made from the new header. It replaces the one it found stale now, told from another
build's by when it was written. Looking its stamp up again would have been simpler, and would have
brought back T-0756: every wrapper's 229 headers looked up on their own.

A wrapper that did not compile shared the object's stamp and recorded no header, so a mended header
gave the old error for good, and a broken one linked the old object at the second build.

## The program's own C and the headers it includes (T-0824; 2026-12-22)

The key of a program's object had its text, `dz`'s headers and the flags, and nothing of the
headers the program imports: an edited macro or inline function was in the library's objects and
not in the program's. The object has the stamp a library's object has now, from the compiler's own
list rather than the importer's: `DZ_CFLAGS` can define what makes a header include another one,
which libclang does not see.

Stamps record full paths. A compiler lists a header as the command line named it, and the next
build may be run from another folder.

## A C++ library's headers are parsed once for its wrappers (T-0765; 2026-12-22)

Each wrapper is an object of its own, and each parsed the library's headers: 398 s for a first build
of `examples/imgui` on Windows, about 50 s now. `share` precompiles a module's prelude for the units
to be compiled over, and deletes it when they are done; the task has the measurements.

- **Batching the units** is what looked best, and is not possible: no linker leaves out one function
  of an object because nothing calls it before it complains of what that function needs, and ImGui's
  demo window is such a function. So D-0146's promise, that what is not called costs nothing, needs
  an object to each.
- **A unit over the prelude lists no headers.** It read what the prelude did, listed once, so its
  stamp is its source and those lines. Each used to hash ImGui's 229 headers again.
- **A name of its own for each build's precompiled header**, since two builds may wrap one library
  at once into the shared folder. GCC finds the file by its name, which must end in `.gch`; the
  others are told it. One left by a build that was stopped is deleted by the next after an hour.
- **A thread to each compile**, not one that starts them all, took 12% off the wrappers' time.

## The installers delete only what they installed (T-0822; 2026-12-22)

Written for `~/.dazzle`, which is nobody else's, they emptied `bin` and `lib` first, so that nothing
of an older release stayed. `DAZZLE_HOME` may name any folder. A list of what was placed does the
same job and cannot reach anything else.

## A fetch from inside a git hook (T-0821; 2026-12-22)

`dz check` in a `post-checkout` or `pre-commit` hook had `GIT_DIR` and `GIT_WORK_TREE` set by git, and
every `git -C <checkout>` it ran obeyed those before its own folder.

## The C++ wrappers are in the project (T-0921; 2026-12-22)

The last of T-0782: `build/wrap/<module>-<key>/`, where the per-user cache had `wrap/std-<key>/`. It
is beside `build/c/` and not in it, since a program, `dz test`, `dz bench`, `--profile` and the web
each write their C in a folder of their own there, and would have compiled the wrappers once each.
The key says what differs, and the oldest folders go as they did in the cache.

A library's folder is in the key as it is again, not from its checkout on. The user's old `wrap/`
is neither read nor deleted, as `git/` is not: a `dz` 0.5 still uses both.

## A C++ header several libraries read is wrapped once (T-0922; 2026-12-22)

An import reads what its headers include, so each ImGui backend, whose header includes `imgui.h`,
declared all of ImGui, and wrapped all of it: the ImGui example compiled 2,858 wrappers, about
700 of them four times over. It compiles 755 now, and its first build takes 20 to 22 s, not 46 to 51 s.

- **A class was already one import's** (`unify_foreign_types`), and the C calls only that one's
  wrappers, so the others' could never be called. They are not written.
- **A function has a symbol for each import**, all of which now name one wrapper: that of the
  import whose own header declares it, else of the first that reads it
  (`dz_c::wrap::same_elsewhere`). It must be one declaration, at one place of one file, read under
  the same defines, since an inline function's body, which its wrapper compiles, may depend on them.
  Only those its headers mention count, which an import now keeps (`Header::defines`): SDL's
  `SDL_MAIN_HANDLED`, which ImGui never reads, kept the SDL backend's 387 copies at first.
- **Each import still checks every class's layout** against its own reading of the header.

## Every header a build parsed is cached for the next (T-0923; 2026-12-23)

The cache of parsed headers (T-0101) is keyed by `LIBCLANG_PATH`, which picks the libclang. But
`dz` sets that variable itself to load the one it finds, so every header a process parsed after its
first was stored under a key no later process asks for. The next build parsed them again, stored
the first of those rightly, and so on: the ImGui example's eight imports took five or six builds
to be all cached, at 0.2 to 0.3 s each. The key takes the user's own setting (`by_hand`) now.

## An edit's build on Windows, measured again (T-0758; 2026-12-23)

The ImGui example, one word of a string changed, with the release `dz`, TCC and the libraries as
DLLs: 1.65 s, and 1.25 s after this. The build stamp was a third of it, 0.52 s, and is 0.19 s.

- **The build stamp passes over a line it has taken.** A library's wrappers list the same 228
  headers, and each list was parsed and looked up in a sorted map of paths, which on Windows
  compares them component by component.
- **The check of the wrappers' stamps asks of a list once** (`Lookups::settled`), its first line
  apart, which is the wrapper's own source. Little of the time was there: opening some 800 files is
  what is left of both.
- **A cached import's files are asked of Windows once**, a folder at a time, not twice each.

## One stamp for a folder of wrappers (T-0758; 2026-12-23)

An edit's build opened the stamp of every C++ wrapper twice, some 800 files for the ImGui example, to
read the same 228 headers in each. A folder has one now, `build/wrap/<module>-<key>/checked`: the
headers, and each object by its size and time. The edit's build went from 1.27 s to 1.11 s.

It is written by the build that checked the objects' own stamps, which stay, and are asked again
once a header changes. They are written one by one as the wrappers compile, so a build that is
stopped keeps what it did. The folder's needs no deleting when an object is compiled again: it says
what one object, by its size and time, was compiled from, and the new one is another.

## `trunc` with the bundled TCC on Windows (T-0924; 2026-12-23)

TCC's own `math.h` for Windows writes `trunc` with constants of a header it does not include, so a
program that called it did not build, and its `truncf` goes through an integer. The runtime's header
defines both for that compiler, by `floor` and `ceil`. No test had called `trunc`; one now holds
`floor`, `ceil`, `round` and `trunc` for both types, at large numbers, below zero and NaN.

## What a build stopped part-way leaves (T-0850; 2026-12-23)

Everything a build says of what it made is removed before the thing is made again, and written after.
Two places wrote it only after. The per-module records were the worse: the store of pieces was new and
the record old, and an edit undone then matched the old record and took the edit's C.

## Two builds at once, and an edit during one (T-0851; 2026-12-23)

A project's `build/c` is locked while it is built, with the system's own file lock rather than a file
that exists: whatever ends the process lets go of it. The heartbeat file CMake trees used is gone.

What a build records of its inputs is taken after the compile, when the compiler's list of them is
known, so an edit made meanwhile was recorded as built. The start is noted now, and an input newer
than it is not recorded at all.

## A compiler upgraded in place (T-0852; 2026-12-23)

Objects were keyed by the compiler's name, so a new compiler at the same path linked the old one's
objects; where that failed under link-time optimisation, `dz` recorded that the toolchain has none and
left it off. Every key names the compiler's file now, by size and time.

## A manifest says only what it can (T-0848; 2026-12-23)

A misspelled key of `[module]` or `[build]`, an unknown table and a repeated key were read past. They
are `DZ0004` now, as `[cpp]`, `[fmt]`, flags and dependencies had it.

## A breakpoint near a function's top (T-0858; 2026-12-23)

The C before a body's first statement is at the line of the function's head, where it counted as the lines
after it and took their breakpoints.

## The extension runs an installed `dz` in place (T-0861; 2026-12-23)

It copied whatever `dazzle.server.path` named, without the libclang beside it. Only a cargo build is copied.

## A project in a folder named `a[b]` (T-0863; 2026-12-23)

The project's path was part of its source patterns, so a folder with `[`, `?` or `*` in its name had no sources, or a
sibling's. It is escaped.

## A union's methods (T-0857; 2026-12-23)

`dz api`, `dz query` and the editor listed a union's variants alone; its methods are in the outline too.

## `std` for the editor, out of the shared temporary folder (T-0862; 2026-12-23)

The copies an editor opens are in the user's cache, written apart and moved into place: under `/tmp` another user
could plant a link and have the server write over a file of this one's.

## What completion offers (T-0859; 2026-12-23)

It read the line as text, so a URL in a string silenced it, and it offered every local of a function, whether
its block had ended or not, and every method, private or not. It reads tokens and scopes, and answers after a
`.` on text and numbers, in a struct literal and after `case`, as spec §17.4 says it does.

## The server on long files (T-0860; 2026-12-23)

Colouring, references and rename looked through the whole file for each name in it. What a file holds is kept by
position (`ide/index.rs`), and a request the editor takes back while it waits is not worked on.

## The profiler's memory: by line, at the peak, by region, and leaks (T-0511, M14, r359; 2026-12-23)

`--profile`'s second piece. A report now says which line of the program allocated what, on
the heap and in regions, what each held when the program held the most, the most each region
held, and what was never freed.

**The line.** The task's design passed the site as `#location` is passed. That is a
parameter through every `std` function that may allocate, in a profiled build only, so the
two builds' `std` would not have been the same program. Instead each thread has the line it
is at, `dz_prof_at`: a program's function sets it before each statement that calls something
and puts the caller's back at each way out, and `std` sets nothing, so what `std` allocates
is the line's that called it. A statement that calls nothing sets nothing
(`ir::drop_idle_lines`).

**The heap.** Every block `std` takes of the C heap goes through `c_malloc`, which in a
profiled build puts sixteen bytes before it: its size and its line. So any thread may free it
and the right line is credited. Each thread counts into its own table, in pages that never
move; a block freed on another thread leaves one table above and the other below zero, and
the sum is right. `std`'s own tables use `own_malloc`, which is not counted.

**The peak.** The lines cannot be added up at every allocation. When what is held passes the
last sum by a hundredth, the next free adds them up first, so the lines are those of a
moment within a hundredth of the peak and a program that climbs to its peak adds them up a
few thousand times at most.

**Regions** say what they hold as a segment or a slot is taken or grown and when they end
(`ScopeArena::hold`), so a region is charged what it took of the stack, not the bytes bumped
in it. The report names each by the number its arena already had (`m_site`, D-0156).

**The end.** The report was written before the program's statics were dropped, which would
have made each static's memory a leak: `atexit` runs the last registered first, and the
profiler registered itself late. `main` now registers it first. A run that ends with a
thread still in a function, or still running, was using what it held, so none of that is
called leaked.

**A report that could not be read** (from T-0510): a program that sets a locale, as
`parse_numbers` does, had its report's one fraction written `56,89`, which is not JSON.

Every `tests/run` program, half with clang and half with gcc, prints profiled what it prints
plain, compiles without a warning and reports no leak; MSVC and TCC give the same numbers as
they do on four that share memory between threads.

## The audit of 2026-12-23: what the C output got wrong (T-0946 to T-0973; 2026-12-23)

Twelve of the second audit's forty tasks were in the C itself, or in what `dz` asks of a C compiler.

**The order arguments run in** was C's, which has none: clang and gcc gave one answer where TCC and
MSVC gave another, and a default ran before what was given. An argument is now complete before a
later one runs wherever the two could tell. The lowering holds a value in a temporary only where a
later argument may write it, so most programs' C did not change.

**A moved value's place** is left at its type's defaults, and several kinds of place had a drop with
no flag: a `for`'s binding, a tuple's parts under a spread, a thread's arguments. The drop then ran
on the defaults. `std`'s types own nothing at their defaults, so only a program's own `drop` could
tell, and no test had one whose default was not empty. `moved_never_dropped` does: every `777` it
once printed was such a drop.

**The bundled TCC** keeps the stack aligned to 16 bytes. A program with a type aligned further is
now built by the system's compiler, as one with its libraries in DLLs already was.

**Nesting** is limited to 1000 deep in the parser (`DZ0225`): the later phases walk the tree by
calling themselves too, so the limit is where a program can be told what is wrong with it.

## A generator of programs that mix features (T-0984 to T-0987; 2026-12-23)

After two audits by hand, `tools/fuzz_mix.py` does by the thousand what they did: it puts ordinary features
together and looks at what comes out. It checks against no model, since a model of ownership would be a
second compiler. Every value says when it is made and when it is dropped, so four C compilers that
disagree, a value dropped twice or never, or AddressSanitizer are each enough to call a program wrong.

It is written loosely, for two reasons. A generator that wrote only valid programs would need the
checker's rules, and would share its mistakes; and what should be refused and is not is run too.

It found a crash in `let v = if c { id_of(&make()) } else { 0 }` that was in every release: where the C
drops a lent value and where its memory goes were each decided by a rule of its own, right on its own.

**A loop's own iterator** was never dropped (T-0992), which the generator could not see: it wrote no
iterator of its own. Dropping it was the small half of the fix. The checker took the loop to end nothing,
so a view into the iterator used after it would have become a use of freed memory.

## The audit of 2026-12-23: ownership, imports and `std` (T-0942 to T-0981, r360 to r363; 2026-12-23)

**Ownership.** Most of what was accepted and unsafe had one shape: a rule stated for the places the walk
had a name for, and silence for the rest. A tuple's part was a place only in a local tuple; a value in no
place at all, an array made where it is indexed, was tied to nothing. `crates/dz_driver/tests/nested_views.rs`
now writes 993 programs, each a view into a nest of two types, refused after what it is in ends and
accepted before. And the walk counted the calls a program writes, not the ones the lowering adds:
`crates/dz_flow/src/implicit.rs` is the one list of those, read by the `Rc` rules and by `#[no_heap]`.

**Imports.** An imported constant was `{integer}` until checking was done and then an `i32`. It is a
literal of its value now, asked by name wherever the checker asks what a literal is.

**A fetched module's paths** were compared as text for a list of manifest keys. Each is now asked where
it is read, through its links.

## A library written for an older Dazzle (T-0937, D-0196, r365), and MinGW's GCC (T-0983; 2026-12-24)

**The note** (DZ0012) is put before a module's first error once everything is sorted, so the terminal,
the JSON and the editor show one diagnostic. An error counts for the file it is shown in, and what is
around a module (git, libclang, a missing folder) gives no note, since a newer version would meet it too.

**MinGW's GCC** misplaces a value aligned past 16 bytes that is passed whole (GCC 54412). `dz` passes over
it for another compiler where a header has such a type and Microsoft's headers are installed, and says
which type and why where it cannot.

## The profiler's waits, threads and drops (T-0515, M14, r366; 2026-12-24)

`--profile` also says what waiting cost, by the line that waited; what starting and joining threads
cost, by the line that started them; and what drops cost, by type.

**Drops** are timed in the function that drops a type, on a stack apart from the functions', so a
function's own time still has the drops it runs. What timing them costs is left out with the calls'.
A value moved from is not counted, nor is a `MutexGuard`, which would cost more to time than the lock.

**Waits.** A lock is tried first and the clock read only when that fails, so one nobody holds costs a
count. `std` is the same in both builds: doing it there under an `#if` moved `std`'s line numbers,
which are in every build's C. The compiler calls another native instead, chosen by which of `std`'s
types the call is in, so a report can tell a channel's lock from a `Mutex`'s.

**What it costs.** Nothing with the profiler off: the C is the same byte for byte but for text under
`#if DZ_PROFILE`. With it on, `json`, which drops 4.7 million small values, is 24% to 61% slower than
under the profiler before; the task has the table.

## A program reads its own profile (T-0512, M14, r381; 2026-12-24)

`Profile::now()`, zones and the report's tables, for a game to draw in its own window (D-0198).

The tables are the report's own: `dz_prof_row_sum` adds one row up over the threads, for the
program while it runs and for the report. So a thread's table is now read by others while it
is written. Its memory counters are atomics that one thread writes, a load and a store with no
locked instruction; its function counters are read whole, and growing the table takes the
profiler's lock. What a timed call costs was measured only as the report was written, since a
processor starts slow; a program that reads the tables has it measured the first time it asks.

A zone keeps its start and how many timed calls its thread had made, and the cost of those
made in it is left out when it is read, as a function's is. So a zone around a thousand calls
is not a thousand timings longer.

A generic's instances, each with a site of its own, were rows of their own in the program and
added up by `dz` afterwards. A site that says what another says now has its number, so they are
one row everywhere, and a recursion through two instances counts its total once.

## The log (T-0513, M14, r382; 2026-12-24)

`log_debug!` and its three neighbours, `--log`, `Log::set_sink`, and `panic!` through the log
(D-0199).

**A call below the level** is an `if` on `false`, not a call left out by the checker: the rules on
moves and borrows then see it, so no level builds what another refuses. The C backend already wrote
only the live side of such an `if`.

**The runtime calls the sink**, not `std`, since a panic is the runtime's and may start in C++. It
writes to standard error first, so a sink that hangs, panics or loses the line loses nothing. A sink
that takes a lock is the ordinary one, and the panicking code may hold that lock: a mutex asked for
by the thread that is telling of its panic is tried for a second and then given up. The check costs
the Windows lock one relaxed load, and the others nothing until a lock is contended.

**The lines a profile keeps** are a ring of 8192, for the program to read and for the trace.

## A trace, and two profiles compared (T-0514, M14, r383; 2026-12-24)

`<name>.trace.json` beside the report, in the "trace event" JSON that Perfetto and Chrome read, and
`dz profile diff` (D-0199).

**Bounded, and cheap where nothing is slow.** A timed call compares what it took with 100
microseconds in ticks, a number the first slow calls work out, since how long a tick is takes the
clock a while to say. Only a slow one is written down, in a ring shared by the threads.

**Events must nest.** The viewer draws a thread's events by their times alone, and one that begins in
another and ends after it is drawn wrongly. A zone was a value a function may return, and such a one
was written as an "async" pair, with its own track; since a zone is a block, none can be.

**A diff matches by name, not line**, or every function below an edit would be one gone and one new.

## A zone is a block, `#profile("physics") { … }` (T-0442, M14, r384; 2026-12-24)

It replaces `Profile::zone`, whose value ended the zone where it was dropped (D-0198).

**The compiler's own, and not `std`'s.** A user's macro has one bracketed group and `!`, so this
spelling could not be declared in Dazzle without wider rules for every macro. It is a statement of the
tree, `StmtKind::Profile`, kept until the checker, so `dz fmt` and `dz expand` print it as it was written
and an error in the block is at the block.

**A guard, and no new way to leave a block.** The checker puts a local whose drop ends the zone
first in the block. What ends a block already drops its locals, last to first, so `return`, `break` out of
two loops and a `defer` need nothing of their own, and the zone has the block's other drops in it.

**No build accepts what another refuses.** With the profiler off the name is still checked, and what it
calls still counts for the rules on moves, under an `if` on `false` as a log call below its level is. For a
literal or a constant there is nothing to count and nothing is written, so the C is a plain block's,
to the letter.

## What a real game found, the first round (T-0995, T-1000 to T-1011; 2026-12-24)

27 entries in `docs/audit-game-2026-12-24.md`, most of them small. Three things were behind several.

**A rule the spec did not state.** Nothing said what form `main` may have, so the checker asked nothing and the
C compiler answered. The same shape as GAME-24, where the spec did say it and only one place followed.

**Recovery that ran too far.** The parser's skip to the end of a statement counted a closing bracket it had not
seen opened as one level down, and so went past the end of the block. One line gave the false "found end of
file" of two entries.

**An answer that existed and was not named.** `File::write_text`, a function's address, a width with decimals.
Each was in the spec, and the game wrote a way round it.

## The biggest files, split by topic (T-1083; 2026-12-24)

Ten files of 4,500 to 9,900 lines are roots of 160 to 3,800 now, each beside a folder of files by topic.
Whole functions moved and none changed, so a program's C is what it was. The run-time's C left its Rust
strings for `crates/dz_c/src/runtime/*.c`, which an editor reads as C; they are included as text, so
`.gitattributes` keeps their line endings.

## What a real game found, recipes and pages (T-1095 to T-1098; 2026-12-24)

GAME-44, 45, 47 and 48 of `docs/audit-game-2026-12-24.md`, all met when one program was built for the
desktop and for a browser.

**A target's folders are its build's to look for** (T-1095). Every table of a recipe is checked on every
platform, which finds a mistake where it is made. A folder can be a build's output, though, so its
absence is no mistake on a machine that does not make that build. Sources stay checked: they are written.

**The web has no pages to give back** (T-1096). T-0479 took the region stack off the web, and what is left,
heap chunks, still gave a large hole's pages back. Emscripten links `madvise` and warns when it is called, so
no build failed, and the corpus compared only what a program printed. It reads the other stream now too.

**What is said of a header stands beside its `import`** (T-1098). A target's table could import a header
and not say one thing about its functions. All that a recipe vouches for goes there now, by the same
code as the base table's. A recipe that imports for another target only was taken for one that forgot to.

**A web link is a compile too** (T-1097). A desktop link takes no level unless it does link-time
optimisation, and the web's was written as one without it. Emscripten's link runs an optimiser over the whole
module, and Asyncify's rewriting of every function is what it has most to clean up after.

## What a real game found, the messages (2026-12-24)

GAME-35, 39, 41, 42, 43 and 49 of `docs/audit-game-2026-12-24.md`: each a mistake whose message said what
the compiler had met and not what to write.


**A value ended early** (T-1099): `drop(xs)` was asked whether it meant `Drop`. It is one of the habits
`unresolved` answers now, with the block and the function that do it. Whether `std` has a name for it is the
user's to say.

**A type's queries** (T-1100) were read only of a path of two segments, so `c::Event::size` was taken for a value
the type did not have. Every type answers them (§5.5), however it is named. Called, `P::size()`, they are told to
be values, and `dz fix` takes the brackets away.

**A struct literal in a condition** (T-1101) gave an error at its first `:` and one at the block after it. A `{`
followed by `name:` can only be a literal, but for a labelled loop, so the parser says so once, reads it as one
and goes on. `V{}` and `V{ 1, 2 }` could be blocks, and are read as before.

**One name twice** (T-1102). The checker finds an item's symbol by its name, so the second `apart` put its
signature over the first's, and the first's body and every call were checked against it. The second has no
symbol now, and a call to such a name says nothing, since it may mean either.

**Two attributes in one pair of brackets** (T-1103), as Rust's `derive` is a list and C#'s attributes are, are
each read and told of once, and the fix writes them on lines of their own.

**One program, two targets** (T-1104). A doc comment above an `#if` is told where it goes. A dependency named only
in a branch this build leaves out is not "never used": the branches `cfg::strip` drops are kept as spans, and
read for the key only when a warning is about to be given. And a callback without `#[main_thread]` is told of
`same_thread` where its module imports C, as one with it was already. GAME-55, found since, went with it: an
empty Emscripten cache, whose headers `emcc --cflags` names before they exist, and a failed CMake step.

## What a function's last statement holds (T-1090; 2026-12-24)

A `!-> void` body's end is inside the last statement's branches, and that one way out was written apart from the
others: it dropped the scopes and not the temporaries around them, so `if let &mut h = rc.clone()` leaked. All
the ways out go through `finish_return` now. The fuzzer had not met it, since every function it writes ends in
a `return` of a value; a script that puts each construct last in each kind of function found it at once.

## An early exit drops in order (T-1091; 2026-12-24)

Temporaries and scopes were two lists, and an exit emptied one and then the other. That is right only while no
scope opens inside a statement that holds a temporary, which every `if let` and `switch` does. A scope records
how many temporaries it opened over, and the exit walks the two lists as one.

## `return g()` is held to the function's type (T-1092; 2026-12-24)

A failure fits every function that may fail, and the checker let the whole result through on the strength of
that. The value inside is checked as any returned value is now, and wrapped for a `T?`.

## A last `loop` that never ends (T-1093; 2026-12-24)

What follows such a loop is not reached, and the C said otherwise in two ways: a success after it in a
`!-> void` function marked `noreturn`, and a `return` with no value where the loop was inside another block of
a function that promises one, which C compilers refuse. One question is asked at both ends of a body now.

## An error's message is where the caller keeps it (T-1094; 2026-12-24)

A caller that placed a failing call in a region drops no error, so one message on the heap is one leak. Three
places broke that promise: the rule that sends a body's values to the heap because a `drop` there may take them,
`return g()`, and closures. The report blamed the handler's `return`; a handler that ends leaked as well, and
every way out was right once everything was on the heap, which is what pointed at the callee.

## `construct` checks what it stores (T-1110; 2026-12-24)

Its arguments were checked with nothing expected of them, so any value went into any place and C had the last
word. It is held to the place's type now, and a reference is the place it refers to.

## The random programs end in every way (T-1117; 2026-12-24)

A generator finds what it writes, and this one wrote no function without a value and none that may fail, so
a clean run said nothing of either. Worth asking of each bug found by hand: could the generator have written
it? Its new endings were tried on the compiler from before the fixes first, which showed that they can.

## A kept library's instances (T-1141; 2026-12-25)

The build after an edit made the instances of the modules it lowered, and a program that left a library's
field at its default used one only the library asks for. The edit corpus had no such program: its libraries
are generated, and each names what it uses. Two answers, since the first can miss a way in: the module asks
for what it reaches through kept ones, and a lookup that finds nothing makes every module's instances and
lowers again. The second alone would have been right, and slower at every edit of a large program (630 ms
for a hundred modules, against 22 for one).
## A depfile that cannot be read means "build again" (T-1166; 2026-12-25)

TCC names its inputs in Windows' code page, and `dz` read the file as UTF-8. The failure was taken for "nothing else was read", so under a folder
named `café` a changed header was never seen. It is read in that code page now, and whatever still cannot be followed leaves no stamp: an
object compiled once too often costs less than one that is wrong.

## `dz fix` says what it leaves (T-1167; 2026-12-25)

`dz fix` counted the diagnostics it could not fix and showed none, so its reader ran `dz check` to learn which. They are printed after the count
now. It checks that each file can be written before it applies anything: a fix may edit two files, and half of one is a different program.

## A library and the applications open beside it (T-1168; 2026-12-25)

The server keeps a project to a manifest, and a file is its nearest one's. That is right for what a library's file means, and wrong for who uses
it. A server with one project for the whole workspace was weighed: a workspace may hold programs that have nothing to do with each other, with
different flags and targets. So the projects stay apart, each knows the manifests of the modules in it, and a question about a name goes to
each that has the file.

## A reader that stops, and a compiler named (T-1169; 2026-12-25)

`println!` panics when its pipe is closed, and four commands had a macro of their own against it. The whole crate has one now, in the four names
everyone writes, so a command added later cannot forget it. `dz expand` printed the tree resolution reads, where a declaration inside a function
has been moved to the module (D-0172); the driver keeps the tree before that move when it is asked to.
## One mistake, one error (T-1242 to T-1247; 2026-12-25)

The messages of the audit that wrote eight programs and then broke each in twenty ways, one at a time. Counting the errors of a program with
one thing wrong found more than reading messages did: a `{` left out of an arm gave seventeen, a `mut` left out of `&mut self` twenty-four.

**In the parser** (T-1242) a cascade is a body read as something else. Where a brace is missing, whether the file has more `{` or more `}` says which one it is,
and the body is then read as the body it is. It is asked only after something was already wrong, so it can be a guess. The rest are habits of other languages that
are told once and read past: `=>`, `while let`, `if let` of a variant, `=` for `==`.

**In the checker** (T-1244) what repeats is a write to one variable that is not `mut`. It is said once for each variable, by looking for the
diagnostic itself: a list of what was said would remember what a quiet check said and took back, and a program with a mistake would then get no error at all.

**A name that is assigned** (T-1243) is near only to a variable. **A help** (T-1245) was held to one test: the program it leads to was written and run.

## A function that takes more than it is given (T-1120, D-0227; 2026-12-24)

Decided for what is stored the same, a pointer and a `Box` named among them. Neither has an optional, so what is left is references, functions and C's text. The checker asks less than the C backend's `niche` answers: a `&T` of a type parameter is a pointer for most `T` and two words for a `&str`, and the checker sees one body for all of them.

## `destroy` then `construct` through a reference (T-1135; 2026-12-24)

The ties walk refused it for the right reason: after a drop, a reference to what was dropped refers to nothing. What it cannot say is that the reference is still good for one thing, being filled. That is a question of what has gone and come back on each path, which the walk that follows moves already answers, joins, loops and `defer`s included, so the place is "moved" there until it is filled.

## `[]` is a slice of nothing (T-1122, D-0228; 2026-12-24)

The error said the array does not outlive the statement, of an array with nothing in it to outlive. Allowing the conversion for a length of zero would have left the slice pointing at a C temporary; giving the literal the slice's own type leaves no array to point at.

## `mut` on one name (T-1123, D-0229; 2026-12-24)

T-1003 had taught the parser to read `let (a, mut b)` only to say it was wrong, so the name was already found. It carries the word now.

## `drop(x)` is told `let _ = x` (T-1121; 2026-12-24)

The help offered a block and a function to write. The owner wants no such function, and the shortest answer was the one it left out.

## A model of the library in Python (T-1260; 2026-12-25)

The random programs of T-0984 need no model, and pay for it: what every compiler gets wrong alike is never seen. `tools/fuzz_std.py` has one,
which a library allows, since Python has the same containers and rounds the same floats. The model has to be right before
the library can be wrong: of the first ten findings nine were its own, `%` of a negative number and what a default sorts as among
them. Tolerances are tight and scaled by what goes in; at a thousandth, the first try, it saw nothing of T-1261.

A program is many cases because a build costs a second and a case a millisecond. What must panic runs apart, once a case. gcc and cl build
these without optimising, which is all that makes them slow; `--release` is for a change to the C.

## The speed of r401 to r492 (2026-12-26)

`bench_ab` over the whole suite on Windows, `bffcbcdc` against everything after it, 7 runs a side, clang and cl: no program is worse past the noise, in time, peak or faults.
`frame` read 1.022x and `words` 1.027x with clang, then 1.014x and 1.008x over 31 runs. `roguelike_frames` is 0.97x, and the server's time and settled memory are as they were.

`ecs_frames` was over its clang pin, 13404 KiB. It peaks at about 14.1 or 14.7 MiB from run to run, with the compiler of `bffcbcdc` as with this one (22 runs each), as its cl pin, a range,
already said. The clang pin is a range now too. Not measured on Linux or macOS.

## The version between releases (T-1364; 2026-12-26)

A build of `master` says the next release's number with `-dev`, its commit and the commit's day. No count of commits, as Zig has: a shallow clone cannot count them, and the day says as much.

## Read once (T-1395, r504; 2026-12-27)

The lowering keeps an operand without a copy where it "can be read twice and give the same value", which was asked of the C, a name, and not of the
program, a `let mut` that the code in between assigns. A loop over a slice was the reported one. Looking at every use of the question found it in receivers too, where
it was a use after free by itself: the ties check takes a call's result to be in the object that the reference was, and the C read the reference after the
arguments had given it another. `rewritten.rs` answers for the program, and says "may" where it cannot tell; the benchmarks' C is what says that it is not asked too much.

## What a condition holds (T-1396, r505; 2026-12-27)

A lowering puts a drop in the innermost scope, and declares what is dropped in the innermost list of statements. The two are not the same place in a
`while`'s condition, nor on the right of `&&`, `||` and `or`: a scope there is the block's, or the loop's, which never ends. `held`, for `&make()`, had
learnt it in T-0994; `or`'s guard had not, so it leaked in the one and did not build in the others. They share `built_at` now.

Dropping the last pass's value where the next one is made looked the natural place, and was wrong twice: the condition may leave before it gets there,
and what runs in between may still read it, which the ties check never said. A pass drops first, then runs its condition.

## The length of a call (T-1397, r506; 2026-12-27)

`ExprKind::Len` of an array wrote the number and never lowered what it was asked of. `effects.rs` is not what says when to: it answers for loops, where a
`return` is no effect, and `(x or return 9).len` has no call in it. `run` leaves out names and their parts, and lowers everything else.

## A text as a trait object (T-1377, r507; 2026-12-27)

A `&` of a text is the text in C, so an object of one has no address to keep. A copy at the call was the easy answer and a use after free by another name:
`fn f(x: &&str) -> &Named in x` would have returned the copy's. The checker says the conversion in the tree now, `object_of_a_copy` says of it whether there is a place, and
the ties check and the lowering ask the same question, so the copy the C makes is the temporary the check knows of. For a `view T` the answer is a copy whatever `T` is at an
instance: a signature that holds for one and not for another would be an error in the caller of a generic function.

## A cast that ends its line ends its statement (T-1439; 2026-12-27)

T-0583 taught the parser that a type ending in `>>` or `?` ends its line, and asked it only at a statement's end. A cast has its value read on before that: the next line's first token made the `<` of `List<List<i32>>` a less-than,
or, where it is also an infix operator, went on with the value and said nothing, so `let a = n as i32?` and `-b` were one subtraction. The error was reported; the silent half was found by putting every start of a line
after each ending and comparing the tree with the one after a single `>`, where the lexer ends the line. That comparison is the test. An expansion has no lines to ask of, so a macro's body still has the fault.

## A rename follows a body's own declarations (T-1483; 2026-12-28)

A `const` or a type declared in a function is lifted out of it before resolution under a name of its own, and what reads a tree afterwards has only that. The editor looked the written name up again,
as a length or a type, and found the module's of the same name: `dz rename` changed the declaration and half its uses, and the program still compiled, with other numbers. The lifting says now which of its names each use is,
and the editor asks that. It was found by renaming at random over `tests/run` and holding each program to its output, which finds what a test of one name cannot: a name written twice.

## A comment after a doc comment (T-1489; 2026-12-28)

`dz fmt` printed the comments before a declaration's first doc comment and none after it, so a note between the docs and the `fn` came out inside the body. The test that puts a comment after every token of the corpus had passed over it:
it compared the comments without their order. Comments put in at random over 5,300 files, held to their order too, found this one mistake and no other.

## Where a fetched file really is, asked once a folder (T-1467; 2026-12-28)

The check that nothing a fetched package names leads out of its checkout followed every path of every recipe to its end, and the checkout's own again each time. A load keeps where each folder is, and asks of a
file only whether it is a link. A folder that is not there yet is not kept: a later package of the same load may be fetched into it, with a link in it.

## A link that failed once (T-1502; 2026-12-28)

A build whose link fails with link-time optimisation is made without it, and that was remembered for good, for a compiler that cannot. On the machine that found it every
one of the 32 failures remembered was something else: a linker killed, one out of memory, a folder not there. The program built after it is slower and says so in a note nobody
reads, and one of them was a side of a benchmark, which made a change look a quarter faster than it was. The link is tried twice, the failure kept a day, and the benchmarks stop at that note.

## `dz dev`, and a program that is its events (T-1580; 2026-12-30)

Hot reload was "a first-class goal" with no design since 0.1. What made it possible is that a program no longer owns its loop: with `on start` and `on tick`, there is a moment when none of
its code is running. The alternative kept coming back as a loop in each library, and a console program had none. Swapping was tried by hand first, with a C host and two shared libraries, before the compiler was touched: it
showed that statics and functions kept as values were the two that went wrong, and both are a pointer more in that build alone. The holes that came later were all of one kind, memory taken for another type, and were found by asking who
else may still hold what the last build made: an earlier build, a thread, a map's buckets. Each is in `crates/dz/tests/dev.rs`.

## A library's events (T-1581; 2026-12-30)

An event is a trait of one function, and its handler the implementation of it for the program's state, written as that before names are resolved. So generics, ownership, both backends and `dz dev` needed
nothing, and what was left was to never show it: each message, the editor, `dz api` and a stack trace say `on win::frame`. Which library's `on tick` runs a program follows from whose events are handled. Two things
came from trying an engine on a window rather than from the design: a library that hands on another's `on tick` is not a second one, and it asks of the state the events of that one it leaves to the program. And one hole was found by reading, before it landed: a
handler that cleared a static let a program's own `on tick` keep a reference into that static over `win::tick(game)`. A handler's clause now names the statics it ends, and each call that runs handlers ends
those (`dz_flow/src/steps/ties/calls.rs`, `handled`); in a library, where they are not known, it ends what every static holds.

## `Reload` (T-1582; 2026-12-30)

What a type does after a swap is a trait rather than an event, so a library's device can have one and the order is the one the fields are written in. It is a drop run the other way: the same walk over a type, parts first
instead of last. The parts only a container's own code can find are reached by a second trait that `std` keeps to itself. None of it is in a build that is not `dz dev`'s, whose C is the same as before.
The hole was in the design and not the code: `reload` runs from the list its value is in, so one that cleared that list through a static or an `Rc` would have gone on in freed memory. A static is refused as it is for `drop`;
for an `Rc` the compiler already knew, for each function, which shared values it ends.

## One way to run a program, and a C library with the loop (T-1587; 2026-12-30)

The first bindings written on T-1581 showed what was wrong with it: the program made its state by itself, and the library then called it to draw in a window it might not have opened. An `on start` that opens none ended
at once, and said nothing. The library makes the state now, by an event, so there is nothing of the program's outside its library's events, and nothing to join.

`on tick<T>` is a loop of `dz`'s, and SDL 3 has one of its own on every system, with callbacks. Handing those over took less than expected, as the pieces were there: a generic function of the state's type is a C function, `same_thread` lets
a C function call what needs the main thread, and a function kept as a value was already the newest one after a swap. What was missing was who owns the state. It is still the runtime, in both builds, and the library asks it through `Program`:
so `dz dev` puts code in between two of SDL's frames as between two ticks. SDL may also call from within an event, where the program asks for its events itself, which would lend the state twice. The binding keeps those for when the first is done.

## The state is kept where one of its types changed (T-1583; 2026-12-30)

Adding a field to a struct of the state started the program again, which is most of what one does to a game as it is made. Each build of a program that `dz dev` runs now has a row for each type of its state, and the
runtime writes the state anew from the old rows and the new.

**What cannot be moved is found before anything is.** The walk down the state goes by value as far as it can, and on behind every pointer with rows that say only what is there. A type that changed and was met behind one cannot be written anew, as
something still has its old address, so the program starts again. A type may be met both ways, and one is enough.

The first form of it had a hole that a test of T-1580 found: a `TypeMap`'s value is in a `Box` of a base, which was met by value, and what may really be in it was not asked. The new code was put in with a value of the old layout behind it. Such a base
leads to all that may be there now, and besides, every type the old check knew to be reachable must have been met: what the rows do not account for starts the program again, whatever the reason they do not.

The state is written back to where it was, in room made for it to grow, since SDL has its address from the start.

A plain `fn` kept in the state, a button's `click: fn(&mut Game)`, is an address in the old code. It would have gone on running that, on a state of the new layout. It becomes the function of the same name in the new code, and
where there is none, the program starts again.

## What is shared, and a static's, is kept too (T-1588; 2026-12-30)

An `Rc`'s value has as many addresses kept of it as there are handles, and a handle may be where no walk goes: on another thread, or in memory a library has. The first thought was a list of those places, asked of the types. The count
says it better. The walk counts the handles it finds, and the block says how many there are: the same number means all were found, and any other starts the program again, whatever has the rest.

A gone field was dropped as its struct was written anew. With values shared, its drop may reach one that is written already, in the layout its code does not know. So the state is walked three times: once to see that all can be done, once to drop, with
everything as the old code left it, and once to write.

A static has no handles. What has its address is code, and the code from before still has the old one. It is only moved where none of that code can run any more, which is asked of what may be kept of it: a function's address, a table of methods, a drop.

## `dz dev` keeps its compiler (T-1596; 2026-12-31)

The plan was to keep in memory what each build reads again. Measured, that was the smaller half. A reload lowered the whole program every time, since the runtime is given a table of every function, and only a whole
lowering knew them all. Each module's part of that table is kept with its C now, so an edit lowers what it reaches, and a program of 50 modules went from 1,070 ms to 410.

The rest is one process for all the builds of a `dz dev`. It is not `dz dev` itself, so that a build that crashes ends nothing. What it keeps is the editor's: trees and checked bodies. Keeping the lowered C in memory as well
gained 3%, and was left out.

A process that builds twice does what no `dz` did before, and it showed: to load libclang sets a variable of the environment, and a build's key holds that variable. The second build took itself for one with other settings.

## `dz dev` with Cranelift (T-1065; 2026-12-31)

The task was a JIT. What a swap needs is a library: Windows walks a stack by the tables of the module it is in, a C library's calls
come in through an address that must stay, and all that was built already for C's. So Cranelift's object takes the place of TCC's in the same link, and 13 of `dz dev`'s 14 tests passed the first time it ran.

The fourteenth asked for a reload with nothing changed, and was told of a swap: the object was written each time, so its library was linked again.

## `Reload` with the same code (T-1605; 2026-12-31)

`Reload` was thought of as what follows new code, so a reload without any did nothing. The user asked what became of a texture. The file a value was read from is not known to `dz dev`,
so all of them run, and whoever asked decides when.

## Cranelift by default for debug builds (T-1606; 2026-12-31)

The user's call (D-0285). A default has to build everything, so what Cranelift refuses goes through C. That is a second build from the
start rather than C for the parts it refuses: the two do not lay out a thread's statics alike, and an object of each in one program was
never tried. The program went to `build/clif/bin/`, and which backend made it would have decided where it is, so both put it in `build/c/bin/` now.

## What std gained gives way in a module for 0.6 (T-0938, D-0196, r561; 2027-01-01)

The task asked what a *removed* spelling does. Reading 0.6's own programs with 0.7 showed that 0.7 removes little, and that `std`
growing is what breaks a library: a new `Rng` beside a library's is an error, and a new method of `Deque`'s own is worse, since it is
called in place of the library's with nothing said. So the compiler keeps a list of what each release's `std` had, and what is not in it
counts only where nothing else has the name. A list of what was *added* would have had to be kept by hand with each change to `std`.

Left refused in every module: what was unsafe. That 0.6 took it is no reason to run it.

## A change of meaning is a warning in a module for 0.6 (T-0939, D-0196, r562; 2027-01-01)

`DZ0013`. 0.7 has one, r529's cast through two references. Keeping the old meaning was the other way D-0196 allows, and nobody can
have wanted it: it printed an address that is another at each run.

## A parameter named `line` that nothing reads (T-1629; 2027-01-01)

The C had it unmarked, as the `line` of each `#line` counted as a use, and `-Wextra` warned. `fuzz_mutate.py` found it in CI, by a program of
the corpus with a line taken out. Directives are no longer read for names.

## What `fuzz_mutate.py` holds the C compiler to, and what a seed stands for (2027-01-01)

CI was red on `build takes long: seed 53, roguelike_sim`. Clang with AddressSanitizer takes two minutes over that program on a busy
machine, with nothing in it changed. A build that takes long is now held to three times what the unchanged program takes, built then, beside the
same work; `dz check` is held to its ten seconds as before, which is what found T-1630. What does not end is stopped with the C compiler it started,
which went on beside the next before. A seed picked its program by its place in the list, so each program added to `tests/run` gave every seed another.
It now picks by a hash of the name and the seed: two more programs change three seeds of the first 300.

## What GCC compiles in a release link (T-1579; 2027-01-01)

9% longer than in 0.5 on `load_once`. It was thought to be `std`'s growing, and it is not: GCC drops what a program does not reach before
it compiles. Two thirds of the growth in what it compiles is the regions' slower path, which every program with a list has. What could go was
Windows' mathematics, fourteen functions behind `volatile` pointers, which GCC keeps whether or not anything calls them.

## A reload lowered the whole program over a binding (T-1646; 2027-01-01)

`tools/bench_reload.py` measures projects of plain modules, and they were fast. The first program over a binding was not: 75 ms of each reload
went on functions that nothing had changed. Each of the reasons ends in the same safe way, by lowering everything, so nothing was ever wrong but the
time, and no test looked at that. One counts the functions now, and a binding is what it is made of.

`std` was instantiated in each build because its instances were once looked for there alone. Since T-1141 an instance is asked for where it is used.

## The line of what a field starts as (T-1648; 2027-01-01)

The random edits found a build in place that differed from one from nothing by one line number, in the debug information. A field with no default
written still has a function that makes it where its type needs one, and the function has the field's line.

## A killed build left its compiler writing under the next (T-1650; 2027-01-01)

Killing `dz` does not end the C compiler it started, which wrote its object or the program over the next build's, once in 384 kills. The next build waits for it now: what
a build starts inherits a locked file, and the lock lasts as long as any of them, on the three systems alike.

## A library's variable named as something of the program's is (T-1647; 2027-01-01)

A variable in a DLL was reached by `#define lives (*__imp_lives)`, which replaced every `lives` of the program's C, a field included. Dazzle's C says `DZ_VAR(lives)`
for it, in both backends, and the plain name is replaced only for a variable that a macro of the header's says. The header reader keeps which those are.

`cl.exe` warned that `std`'s locals called `level` hide the header's variable (C4459), which is off now. Looking for a function where that is wrong found two: a parameter with the name that
a macro of the header's says was what the macro called, and a temporary could have the name of a variable it was made from (T-1651). And `dz query` shows a header by its path in the project where the project is
reached through a link, or by a short name of Windows' (T-1652).

## `dz query rl::Window`, and `rl` alone (T-1638; 2027-01-01)

A target was looked for among the paths of declarations, which begin with the name a module gives itself, so the one way a program writes a
binding's type was the way that did not find it. It is resolved as a path in the project's own files now, after the project's own declarations
and before the others', which finds what a dependency exports, what a C header declares and a dependency itself. Renaming a dependency is
refused, and says where its name is: a manifest is not a file that a rename is tried on.

## A sum that does not fit stops a debug build (T-1640, T-1639; 2027-01-01)

It was to be in every build, and the table said no: a loop over a list that is nothing but sums ran five times as long, since no C compiler
vectorises a sum that may stop. So a release build wraps as it did, its C the same text as before but for the wraps that `std` now writes out, and `[build]
check_overflow` turns the stop on there.

In a debug build's C a sum is a call, `dz_sum_i32(a, b, &where)`, so that each operand is worked out once and the C stays one expression. Cranelift knows those calls by
name and makes each the processor's sum and a jump to a cold block. The wraps written out, `wrapping_add` and its like, are in every build the C that `a + b` is in a
release one: with that the bench programs built with `--release` have the same instructions as before the change.

Each sum has a place to name, and a reload puts every place in its object: 20 ms more in a program of fifty modules. So in a debug build a function's places are one
constant with a row for each, and `std`'s, whose lines never move, are named by what they say. A release build's are as they were.

What is worked out while compiling says whether it fitted, and the checker asks each sum once, at the end of a body, when the literals have their types. A constant that did
not fit has no value, so what reads it says nothing more.

Which sums are checked in release goes by the file of the body being lowered, so nothing had to be marked: a generic's instance has its writer's file, a default is a body
of its own, and what a macro makes is in the body that invokes it. A module for 0.6 was to keep its wraps, and was not: a debug build that checks the game and not
the engine it stands on was no help to the owner.

## `eprintln!` into a pipe on Windows (T-1655; 2027-01-02)

Windows' C holds what goes to standard error in a pipe or a file, as it does standard output's, so a program that ran on, or was stopped, had said nothing. `dz_write_stream`
sends it out at each write there. It was found by a test whose program never ended: what it had been given was not to be read.

## A test with parameters is run with many values (T-1636, D-0290; 2027-01-02)

`#[test] fn damage(mut player: Player, amount: u32)` was refused; now `dz test` makes many players and amounts. What makes them is Dazzle text, added to the file the test is in for a second analysis.
Three other ways were looked at. `std`'s reflection needs an `impl` for each type, which is a thing added to the struct. Making the typed tree by hand skips the checker, which is what says whether the test
may write a field. Making bytes from outside knows nothing of a `String`. Text has the checker's own rules for nothing, and a mistake in it is an ordinary error.

Each value is made from whole numbers, and the search for a smaller failure works on those alone: items out of lists, each number to 0, then by halves, then two at once by the same amount, for what must
be equal or apart. It knows no type, so it needed nothing for each, and an array of structs of optionals gets smaller like a number. A try is a run of the program, 12 ms on Windows, so a failure is
made small in half a second to one.

A run that ends the program cannot say after what it was given, so each says it before. That found T-1655.

## `dz query uses` (T-1637; 2027-01-02)

Every way out of a Dazzle program is a function with no body: one of `std`'s natives, or C. So nothing says by hand that `File::read_text`
touches files: the natives are sorted (`ide/uses.rs`), and what a function of `std` touches is what its body reaches, through whatever it
calls. A test reads every `extern fn` of `std`'s and refuses one that is not sorted. Two things are not simply that. `Random` takes its first
number from the clocks, so what reaches the time in `std/random` is randomness. And a trait's function is the type's it is implemented for,
or one iterator that read a folder would make every `for` touch files.

A library is what the project depends on with everything that leads on from it, or `dz query uses rl` would find nothing: the raylib binding's
`Window` is declared in a module of its own, which `rl` exports. What is listed is written as the project writes it, `rl::Window::open`, which
`dz query references` takes.

**The function that calls `std` or the library is listed, not the ones that call it**: the list is of places, and `dz query references` follows
a function to its callers. What is printed is left out, since nearly every function would be there for a `println!`.

## A thread's own statics past 8 KiB, by Cranelift (T-1658; 2027-01-02)

One static of 64 KiB in a library sent every debug build of its users through C, since `rt.c` is compiled once for all programs and has a fixed room beside each thread. A program with more now has all of
them on the heap. The room is the runtime's to free (`dz_thread_room`), after the statics are dropped and not as another of the system's end-of-thread calls, whose order no system promises: a room freed first would
be made again, fresh, and the statics in it never dropped. A thread that a C library made has the same: its rounds of drops, for a drop that builds another static, are now the runtime's own on every system.

## `windows.h`'s `InterlockedExchange` with the bundled TCC (T-1661; 2027-01-02)

`_mingw.h` wrote two of GCC's `__sync` builtins by `__atomic_exchange_n` and `__atomic_compare_exchange_n`, which TCC does not have: a C source that called `InterlockedExchange` or
`InterlockedCompareExchange` did not link. They are made of the two without `_n` now, and the release check calls both.
