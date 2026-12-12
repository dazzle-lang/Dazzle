# Whole-program benchmarks: Dazzle against C++ (and Rust)

`tests/bench` compares Dazzle and C++ one construct at a time: an indexed load, a
destructor, a virtual call. That shows the constructs compile to the same thing. It does not
show what a *program* costs. These do: sixteen programs a C++ programmer would recognise as
real work, each written in Dazzle, C++ and Rust, idiomatically, and timed end to end (T-0090).
`nbody` is the one that runs on every core. The last five were written for how Dazzle's
regions keep their memory (T-0471, T-0476) and given their C++ and Rust halves after, so
the same programs say how a frame's temporaries cost in each language. Every run
recorded is kept in [`HISTORY.md`](HISTORY.md), so a change that makes Dazzle's side slower
shows as a ratio that moved (T-0075).

| Program | What it does | What it leans on |
|---|---|---|
| `ecs` | a battle of 600 units in two teams for 100 steps, on an entity-component-system library of its own: each step moves every unit, pushes apart those that overlap, lets each strike the nearest enemy in reach or close in on it, and replaces the dead. In Rust three ways (below) | a generic `World` holding any component type, found by `typeid_of`, in a `Box` of an abstract base; sparse sets; systems as function values; a query inside a query over the same storages, writing both entities; a write to another unit's component while walking positions; despawning and spawning after the loops |
| `astar` | 200 A* searches across a 400×400 grid with 30% walls | a generic binary heap bounded by `Ord`; `HashMap` keyed by a struct with its own `Hash`; two maps, a heap and a path allocated and dropped per search; bounds-checked grid reads; optionals |
| `generics` | runs one generic driver for six key types, from `i64` to `Pair<String, u16>`: 200,000 keys added to an ordered map, 200,000 lookups, and 200,000 more keys sorted, counted and searched (T-0075) | the program's own generic code instantiated six times over: an AVL tree map in one `List`, bounded by `Ord` and two traits of the program's; a quicksort, a binary search and a count of distinct elements; a `Pair<A, B>` whose `Eq`, `Ord` and `Digest` come from its parts'; keys and values made through function values. The C++ half is the same code as templates |
| `frame` | a game's frame loop: 10,000 units wander a world a camera pans across, and for 600 frames a renderer rebuilds its draw list, one command per unit in view, each with a formatted label and a trail of two to eight points, then folds it into a checksum (T-0120) | a container that lives for the whole program, a private `List<Command>`, emptied and refilled every frame with values that own memory (a `String` and a `List<Point>` each), so about 6 million allocations that live one frame; `format!`; a type's own tie and `kills`/`sends` clauses |
| `expr` | generates 100,000 `let` statements (8 MB of text), tokenizes them, parses each into a tree and evaluates it; about one in eight fails on purpose | `String` building, `str` views of words as map keys, tokens as a tagged union (24 bytes, as Rust's enum and C++'s `std::variant`), a tagged union of `Box`es (a tree that frees itself), recursion, `!->` errors propagated with `or return` |
| `json` | generates 100,000 records as a JSON document (17 MB), parses it into a tree, turns the tree into a `List<Record>`, and writes the records back out compactly (13 MB) | a parser over bytes reporting through `!->`, a recursive tagged union of `String`s and `List`s built and freed, `parse_f64` and float formatting, copying text out of the tree, and a writer written once against reflection's type table (the C++ half writes `to_json` by hand) |
| `nbody` | gravity among 4,000 bodies for 60 steps: each step every body's acceleration is computed from all the others on every core, then the bodies move on one (2026-11-28) | `parallel for` over a list, each pass writing its own element and reading another list every pass shares (spec §22.3), started once a step. The C++ and Rust halves start a thread per core each step, `std::thread` and `std::thread::scope`, since neither standard library has a pool; both are built with `-ffp-contract=off`, as all three must agree on every bit |
| `raytrace` | renders the ray tracer of `examples/stb`, without the PNG, at 960×540 with 16 rays a pixel: spheres, a checkered floor, soft shadows and mirrors | `f32` arithmetic through `std::math`'s `Vec3` and its operator traits, small structs passed and returned by value, `sqrt`, `pow`, `exp`, `sin` and `cos`, tagged unions switched on in the inner loop, `Hit?` returned from every intersection test, recursion |
| `words` | generates 2,000,000 words of text (13 MB) and counts every distinct word, then sorts the counts | `split_whitespace`, a reused `String` buffer, hashing and comparing text, looking a `String` key up by `str`, copying `String`s, `sort_by` |
| `frame_systems` | a game's frame of several systems for 600 frames, each timed: particles every frame (2–3 MiB, sorted by key), A* queries on about half the frames, a 6–14 MiB spike of a `HashMap` and its sorted keys followed by one to four idle frames, and 300 small labels (T-0471) | temporaries that come and go at different sizes and rates, each system's in the region of its own call; `HashMap`s and a `BinaryHeap` that grow and rehash; the frame time's median, 99th percentile and slowest |
| `frame_temps` | 500 frames, each building 100,000 to 130,000 particles (about 4 MiB) and a label for every 64th in fresh lists, folded into a checksum and thrown away (T-0471) | large arrays that grow by doubling and live one frame, in the region of the loop's body |
| `load_once` | a 128 MiB list filled in a function and dropped, as loading a level's file might, then another 128 MiB the program keeps (T-0471) | a large temporary used once, whose memory must be free again before the kept data is built: the peak is one list, not two |
| `parse_then_build` | 2,000,000 small strings built and summed in a function, as parsing a file might, then 2,000,000 more the program keeps | many small temporaries in a region, then data kept on the heap: whether the first's memory is held while the second grows |
| `short_threads` | 20,000 threads started one after another, each filling a list of 1,000 numbers and adding its sum to an atomic total (T-0476) | what a thread's memory costs it to start and end; `std::thread` and `thread::spawn` in the C++ and Rust halves |
| `ecs_frames` | the ECS as `examples/ecs`'s README teaches it: 60,000 units for 200 frames, on a copy of `ecs`'s library with no `#[inline]` and systems that may lend the world to threads; one system runs movement, ageing and healing at once in a `parallel` block, each given only its query, another builds a snapshot of every unit and a count per cell fresh each frame and stores them in the world, replacing the last; units hurt by enemies in their cell or past their lifespan are replaced, about 1,500 a frame (T-0524) | a world lent to a `parallel` block (spec §22.12), and so built in a shared region with every list made for it (D-0161; on the heap until r252, T-0521); a 1.2 MB list made and stored each frame, dropping the last (T-0522); a library's small methods called across modules unmarked (T-0523). The C++ and Rust halves share `ecs`'s libraries (Rust's copied) and run the three systems on threads of their own, `std::thread` and `std::thread::scope`. The Dazzle half has five more forms, held against each other by `tools/bench_ecs_frames.py` (below), two of them a command buffer the systems ask instead of growing the world, so the lent world stays in a region (`buffered`, T-0549); `forms_args.txt` has the test suite check each prints the default's checksum |
| `double_buffer` | a game's event queue as a double buffer: 8 levels of 100 frames, each spawning 30,000 to 50,000 events into the queue, taking them all with `take` and handling them, which queues deaths and respawns for the next frame into the list just emptied (T-0566) | `take` on a list in a region, which leaves it empty in its own home, refilled the same frame while the taken batch is alive and dropped after; `level` (the default) makes the queue in a function's region, which recurs once a level, and `run` in `main`'s, which lives the whole run. The C++ and Rust halves take with `std::exchange` and `mem::take`, on the heap |

Each program is a folder: `src/main.dz` and `dazzle.toml` are the Dazzle half,
`main.cpp` is the C++ half, and `rust/` is the Rust half, a Cargo crate.

`roguelike_frames` and `server` are the exceptions: neither has a `main.cpp`, so these
tables leave them out. `roguelike_frames` is the roguelike of `examples/roguelike` played by
its autopilot, each turn building the strings its window draws, and it is here for
`tools/bench_regions.py` to measure placement over a real program's frame loop (T-0312).
`tools/bench_ab.py` holds two `dz` compilers against each other over the Dazzle halves, by
default the last commit and the working tree: time, peak memory, page faults and, with
`--instructions`, callgrind's count, with what moved marked. It is the gate for a change to
where memory goes (T-0553).

`server` is a server's memory over time, worker threads handling a stream of requests with
one large one among them, which `tools/bench_server.py` samples as it runs against its Rust
half (T-0476).

**`ecs_frames` is also measured against itself** (T-0536), since C++ and Rust cannot say
what it should cost: written the obvious way, they make a fresh list each frame as its default
form does, and pay what Dazzle's heap did, so a ratio against them looked fine while the same
program ran 1.6 times Goose's (T-0525). Two more arguments choose the Dazzle half's form, the
snapshot `fresh` or `kept` (refilled in place, as a program tuned by hand does and Goose
makes every program) and the world `lent` to its systems' `parallel` block, used `alone`,
nothing lent, or `buffered`: lent to systems that never grow it, which ask a command buffer
applied after each where the world is made (T-0549); every form prints the same checksum.
`tools/bench_ecs_frames.py` runs all six
on the heap, with regions, and by an older `dz`, and says what `fresh` costs over `kept` in
time and page faults a frame. When placement and the runtime are right, nothing: a world lent
to threads is in a shared region (D-0161) and one that is not in a region that never ends, and
either keeps a list rebuilt every frame in the same memory (T-0521, T-0522).

The five memory programs are also measured against Dazzle's own heap, built with regions
off, and against older `dz`s: `tools/bench_memory.py` for run time, peak memory and page
faults (the website's tables), `tools/bench_frame_temps.py` for `frame_temps` against the
same program with its lists kept outside the loop and cleared, the idiom no one should need
([`FRAME_TEMPS.md`](FRAME_TEMPS.md) holds its latest published run),
`tools/bench_frame_systems.py` for `frame_systems`' frame times, and `tools/bench_regions.py`
for `load_once`'s peak, held to the heap's. Their C++ and Rust halves are written as anyone
writes those programs, a fresh `std::vector` or `Vec` where the Dazzle half builds a fresh
list, with no arena of their own.

## The rules

- **The C++ is what a reviewer would accept.** `std::vector`, `std::unordered_map`,
  `std::priority_queue`, `std::string` and `std::string_view`, `std::unique_ptr`,
  `std::variant` with `std::visit`, `std::sort`. RAII throughout, nothing hand-tuned that
  the Dazzle side lacks, and nothing tuned on the Dazzle side either: each half uses its own
  standard library the obvious way, as benchmarks between languages usually do. So a
  ratio includes each library's design choices, and a report says so where one decides
  it. The largest is the hash table: Dazzle's `HashMap` is a SwissTable, one array of
  slots probed eight at a time, where `std::unordered_map` allocates a node per entry.
  That is most of `astar`'s lead: measured once with Dazzle's map, heap and sort ported
  line for line into the C++ half (2026-11-04), `astar` was even with C++ (1.00× and
  1.01×), `expr` 1.13–1.19× and `words` 1.13–1.29×. The exception is `generics`, whose
  question is not a library but what instantiating a program's own generic code costs:
  both halves write the same map and algorithms, so `std::map` and `std::sort` do not
  stand in for them, as `ecs` writes its own library in each language.
- **Memory goes where each language puts it.** Dazzle code names no allocator: the
  compiler places each value (spec §14.6), in the region of the function that builds it
  when it never leaves, where the caller keeps it when it is returned, and on the heap
  otherwise. Every build places memory so (T-0152); `DZ_REGIONS=0` puts everything on
  the heap, and `tools/bench_regions.py` measures the two against each other. Until r104 the programs chose by hand:
  `expr` put each statement's tree in the per-thread arena `Allocators::Temp`, reset
  before the next, and `words` its whole count, each 5–11% faster for it, while `astar`
  kept the heap, which the arena made about 5% slower and 30% larger. Placement does not
  reach those allocations yet; T-0119 records what that costs. The C++ halves use the
  default heap allocator, which is what the standard containers do unless asked otherwise.
  C++17 can be asked: `std::pmr::monotonic_buffer_resource` is the same idea. So these
  numbers compare each language used the way its own library suggests, not two identical
  allocation strategies.
- **Both halves compute the same thing.** The input is generated by the same SplitMix64,
  written out on both sides, and every program prints a `checksum` line that covers its
  whole result, not just its size: the path cells in order, every statement's value, every
  word with its count in sorted order. Orders that could tie are made total, so the two
  halves agree even though their heaps and sorts are different algorithms.
  `raytrace`'s checksum is over the image's bytes, as a PNG would hold them, and the two
  halves agree on every byte: each float expression is the one the other half writes, in
  the same order, with the same `<cmath>` functions (`sqrtf`, `powf`, `expf`, `sinf`,
  `cosf`, `floorf`), and both are built with `-ffp-contract=off`. Without it a compiler
  may fuse `a * b + c` into one rounding where the target has a fused multiply-add, and
  Dazzle's generated code splits some expressions into statements where the C++ half does
  not, so the halves could fuse differently. On x86-64 without `-march` there is no such
  instruction and the flag changes nothing; built for `x86-64-v3`, both halves fused alike
  and still agreed, but on a different image.
  `tools/bench_programs.py` refuses to report a pair whose checksums differ, and the test
  suite holds every pair to it on a small input (`quick_args.txt`, run by
  `whole_program_benchmarks_agree_with_their_cpp_halves` in `crates/dz/tests/run.rs`).
- **Same compiler, same optimisation.** For each compiler, the Dazzle half is built by
  `dz build --release --cxx <compiler>`, and the C++ half by the same compiler with the same
  flags: `-std=c++17 -O2 -fno-exceptions -fno-rtti`. One flag differs since 2026-11-29: with
  clang, Dazzle's release build links with ThinLTO (spec §16.5), while the C++ half keeps
  `-flto=auto`, which is full LTO of its one file. Dazzle's generated code also gets
  `-fwrapv`, because integer arithmetic wraps in Dazzle (spec §5.1), and
  `-fno-finite-loops -fno-strict-aliasing`, which define two more things C++ leaves
  undefined (§16.5); those are Dazzle's cost to carry, so the C++ does not get them. A
  program's `cxx_flags.txt` holds flags both of its halves get, the Dazzle half through
  `DZ_CXXFLAGS`: `raytrace`'s and `ecs`'s `-ffp-contract=off`. Every half's optimised build,
  in all three languages, starts each function and loop on a 64-byte boundary (T-0346),
  since where a hot loop lands moved `ecs`'s Dazzle half with clang by 8.6% with no change
  to its code; `--natural-layout` builds without it. Without exceptions, C++ reports a failure as a value,
  as Dazzle does; `expr` has the small `Result` type a codebase built that way writes in place
  of C++23's `std::expected`.
- **The Rust is what a reviewer would accept** (2026-11-28; `ecs`'s since T-0172). Safe
  code, the standard library alone, used the obvious way: `Vec`, `String`, `Box`, enums and
  `match`, `Result` and `?`, `BinaryHeap`, `sort_unstable_by` where the C++ uses
  `std::sort`, and `HashMap` with its default hasher, SipHash, which resists crafted keys
  and costs more per key than the others' hashes, so it weighs on `astar` and `words`. It is
  built by `cargo build --release` at `opt-level = 2` with whole-program LTO and
  `panic = "abort"`, as the C++ half is built without exceptions, with no dependencies and a
  checked-in `Cargo.lock`. Where idiomatic Rust differs in what it does, it does it:
  iterating a `Vec` checks no index where Dazzle indexes with a check, and `expr` keys its
  map with `&str` borrowed from the program, as the C++ does with `string_view`.
- **Threads come from each language's standard library**, as everything else does. Dazzle's
  `parallel for` runs on its pool of workers, kept from loop to loop; C++17 and Rust have no
  pool in their standard libraries, so `nbody`'s halves start and join threads each step,
  which a codebase with TBB or rayon would not. Each splits the work into one contiguous
  range per core.
- **Timed from outside, as a user would.** Each run is a whole process, generation and
  teardown included, started by a small helper (`measure.cpp`) that also reads its peak
  resident memory. The two halves run alternately, ten times each, and the report gives the
  median. Build time is measured for all three, in debug and release, as the median of three
  builds: from clean (an empty `build/` or `target/` folder), and after a one-line change, a
  function appended to the program's source. Rust is built by `cargo build`, one binary at a
  time. `dz build --timings` says where Dazzle's time went, phase by phase.

## `ecs`: a library and a game, in three languages

`ecs` is two things in each language: a small entity-component-system library, and a game
that uses it by making a `World`, registering systems and stepping it. The library is the
same design in all three (T-0172): entities are a slot and a generation; each component
type has a sparse set, a dense array of values beside an index from entity to row, made the
first time an entity is given one and found again by the type's id in a map; a query walks
the smallest of its storages and probes the others; a resource is a component of the world's
own entity. C++'s and Rust's query takes two component types; Dazzle's, since T-0301, takes
any number, each `&T` to read or `&mut T` to write (`world.query<&Position, &mut Velocity>()`),
which is what lets two systems on different components run side by side in a `parallel`
block. It runs in the time Dazzle's own two-component query did, once gcc was given loop
unswitching ([T-0436](../../docs/tasks/T-0436-ecs-query-over-pack-costs-1.md)), and 10% less with gcc
since it keeps each storage's row in a tuple of its own, `(..usize per A)`, and stops at the
first storage without the entity ([T-0520](../../docs/tasks/T-0520-pack-tuple-can-hold-one-value.md)). Dazzle's is `libs/ecs`, a module of its own; C++'s is `ecs.hpp`; Rust's is
`rust/src/ecs.rs`. Each keeps its storages behind its language's handle to a base: a
`Box` of an abstract `AnyStorage` in Dazzle, a `unique_ptr<AnyStorage>` in C++, a
`Box<dyn AnyStorage>` in Rust, and turns one back into the component's storage the
language's way: an unchecked cast inside `unsafe` in Dazzle, `static_cast` in C++,
`downcast_mut` in Rust. No ECS library from outside is used: the comparison is between
languages, and a library's own design (archetypes, say) would decide the numbers.

Two of the game's systems are why it exists:

- **`separate`** nests a query inside a query over the same two storages and writes both
  units' velocities.
- **`fight`** walks positions and teams, and writes another unit's health.

In Dazzle both are written directly. Writing through a view moves nothing, so two views of
one storage may be live at once (spec §6.7), while a `spawn` or `despawn` inside either loop
would move a storage, and is refused (`DZ0413`). C++ allows both, the unsafe one included.
Rust allows neither, so its half is written three ways, each a binary of the crate, and the
report times all three:

| Version | `separate` and `fight` |
|---|---|
| `collect` | the nested queries borrow the world shared; what they decide is gathered into a list and written after the loops. The usual answer in Rust |
| `disjoint` | the storages a system needs are taken at once (`get_disjoint_mut` on the world's list of them), and the loops walk rows by index, taking two velocities at once with `get_disjoint_mut` where one unit writes another's |
| `cell` | velocity and health are stored as `Cell`s, so every query borrows the world shared and nests as in Dazzle; a write is a `get` and a `set` |

**Across cores** (T-0295). As written, neither system can split its loop: each writes a
unit other than its pass's own. `battle <units> <steps> parallel` runs the Dazzle half's
other versions of both, each a `parallel for` (spec §22.3) whose pass writes only its unit's
slot of a list made before the loop, from copies of the positions every pass reads, with a
serial loop that puts the slots back. `separate`'s slot adds its pushes in the order the
serial pair walk would have, and `fight` splits only the search for the nearest enemy, so
the checksum is the serial run's, which `parallel_args.txt` has the test suite check. The
mode is Dazzle's alone and the timed runs leave it out: a half on every core beside serial
ones is not the comparison this table makes.

All five programs print the same checksum. Both Dazzle and Rust check
every index; C++ checks none. `ecs` and `raytrace` both get `-ffp-contract=off`, so that the
floating-point sums agree to the bit.

## Running it

```bash
cargo build --release -p dz
python tools/bench_programs.py                    # every program, clang++ and g++
python tools/bench_programs.py --cxx g++ --runs 20 words
python tools/bench_programs.py --quick            # small inputs: do the halves agree?
python tools/bench_programs.py --markdown tests/bench_programs/RESULTS.md --json out.json
python tools/bench_programs.py --record --markdown tests/bench_programs/RESULTS.md
python tools/bench_programs.py --check            # exit 1 if a ratio got worse
python tools/bench_history.py record out.json     # record a run after looking at it
```

Every full run ends by comparing itself with the last run recorded on the same CPU and the
same C++ compiler, program by program, and marks a ratio **worse** when it grew by more
than 10% for run time or 20% for a build from clean. It compares ratios, never absolute
times, because the two halves of one run share the machine's state and the ratio moves
much less than either time. The thresholds are loose on purpose: they catch a change of
kind (an inlining lost, a copy where there was a move) rather than of degree, which a
quiet run's ratio would cross by noise. `--record` adds the run to
[`history.jsonl`](history.jsonl), one line per program and compiler, with both halves'
times, peak memory, builds and Dazzle's own phases, and writes [`HISTORY.md`](HISTORY.md)
from it. Record a run that is published in `RESULTS.md`, so the two agree; a run on a busy
machine is better not recorded. The history before 2026-11-17 is every version of
`RESULTS.md` git held, read back by `python tools/bench_history.py backfill`.

**The website follows what is recorded here.** A recorded run of the whole suite in release
also writes itself, every measurement with its version, date, commit and summary, to
[`latest.json`](latest.json); the website's build reads it from `master` and shows it as the
language as it is being built, the newest point of its versions chart. Likewise
`python tools/bench_memory.py --record --build current=target/release/dz --build 0.4=<0.4's
dz>` writes `memory-<system>.json` (`linux`, `windows`, `macos`), each program against the
heap and the last release, which the benchmarks page draws as a table for that system.
Commit what they write, and the page follows at its next build (daily, or a push to the
site): nothing is copied into the site by hand.

Use a release build of `dz`: a debug one makes Dazzle's build time look worse than it is.
Close everything else first; the report prints the load average before and after, and a
busy machine shows up in the numbers.

## Over a long run

`tools/bench_long_run.py` runs `roguelike_frames`, the game of `examples/roguelike` played
by its autopilot, at 2,000, 20,000 and 200,000 turns, built by each `dz` named and with
every value on the heap, and reports each frame's median, 99th and 99.9th percentile and
longest, with peak memory and page faults: whether a real program's frames and memory stay
flat as it plays (T-0491).

`--program game_frames` runs the other game it knows, at 1,000, 10,000 and 100,000 frames:
a real-time arena of up to 20,000 units in two armies, steering by a flow field rebuilt with
each level, shooting, colliding through a grid rebuilt every frame, bursting into thousands
of sparks, drawn through a list of keys sorted every frame, with a minimap, a HUD of
formatted strings, a kill feed and an autosave every 1,000 frames. Waves of up to 5,000
units and a new level every 2,500 frames are its spikes. Where the roguelike's frame takes
a few microseconds, this one's takes half a millisecond, most of it temporaries (T-0492).

## At scale

These programs are small. `tools/bench_scale.py` generates projects of up to 100 modules, in
Dazzle, C++ and Rust, and times a build from clean, with nothing changed, and after a change
to one module; [`SCALE.md`](SCALE.md) has every run.

## Results

The latest run is in [`RESULTS.md`](RESULTS.md), with the machine, the compilers, the
commit and the load average it ran under. Both halves' absolute times move by 10–20% from
one sitting to the next on the same machine, while the ratio within a run moves much less;
compare ratios, and only between halves of the same run.

What the first runs showed (2026-10-24, Ryzen 7 H 255, clang 23 and GCC 16, `-O2`):

- **Dazzle takes 1.3× to 2.1× as long as C++.** It is closer with g++ (1.3–1.45×) than
  with clang (1.55–2.1×) on every program.
- **`words`: the sort is most of the gap.** `List::sort_by` is a heapsort calling its
  comparison through a function pointer; it takes about 100 ms where `std::sort` takes about
  19 ms ([T-0096](../../docs/tasks/T-0096-list-sort-by-heapsort-through-function.md)).
  Generating the text and counting it are within about 1.3×. Peak memory is 71 MiB
  against 32: on the global heap it was 44, and the arena adds the rest, because what a
  growing text or table leaves behind is not reused. Most of the 44 is the words
  themselves: a `std::string` of up to 15 bytes stores its text inline, and a Dazzle
  `String` always allocates.
- **`expr`: parsing is most of the gap.** Every level of the parser returns a union through
  `!->`, and each step costs a default construction, two moves that reset their source, and
  a drop. `Box` is also five times the size of `unique_ptr`
  ([T-0097](../../docs/tasks/T-0097-moving-union-through-fallible-result-costs.md)); it is
  one word since 2026-11-14 ([T-0229](../../docs/tasks/T-0229-box-in-one-word-its-allocator.md)),
  and `Expr` 32 bytes where it was 64, which moved `expr` 2% slower on clang++ and 5% faster
  on g++, and its peak memory not at all, since each statement's tree is dropped before the
  next is parsed. Most of the 4.7% `~Box` then cost clang++ was the drop of boxes already
  empty: a variant literal now builds its payload in place, and a moved-from union is left
  in its plain first variant (2026-11-16,
  [T-0231](../../docs/tasks/T-0231-moved-from-value-drop-called-though.md)), and `expr` is
  0.96× on clang++, from 1.04×, and 0.87× on g++ as it was. Before
  this benchmark, `let tokens = tokenize(...) or { ... }` copied the whole token list twice.
  That is fixed: it now moves, and peak memory went from 298 MiB to 140, below C++'s 151.
- **`astar`** is 1.3× on g++ and 1.55× on clang. It has not been broken down yet.
- **`raytrace`** (added 2026-11-14, T-0174) was 1.25× its C++ half on clang++ and 1.11× on
  g++. Most of the clang++ gap was one function: `intersect`, private and called from one
  place, was inlined in the C++ half, whose functions are in an anonymous namespace, and not
  in Dazzle's, where it had external linkage. Such functions are now `static` in the
  generated C++ ([T-0221](../../docs/tasks/T-0221-module-private-functions-have-external-linkage.md)),
  and it was 1.10× on both. With a number on the left of an operator typed as the right
  operand (`0.5 * x` was computed in `double`) and a union's `switch` ending in `else`, it is
  1.07×. A hand-written version of its four hot functions on the same types showed the
  shape of the generated code was most of what was left, and on g++ it was one shape: an
  optional assigned its value was built as a temporary through a by-value parameter and
  copied in, and an empty one built its whole payload. With both gone from the runtime
  (2026-11-15) it is 0.97× on g++ and 1.06× on clang++, where what is left is the layout
  of the types
  ([T-0222](../../docs/tasks/T-0222-empty-optional-builds-its-whole-payload.md)).
- **`ecs`** (added 2026-11-17, T-0172) was 1.35× its C++ half on clang++ and 1.41× on g++,
  the first program to index arrays in tight loops, every index checked
  ([T-0240](../../docs/tasks/T-0240-ecs-dazzle-1-35-1-41x.md)). Two things were most of
  it, neither the checks: on g++, the function a failing check calls was not
  `[[noreturn]]`, so after every check g++ assumed it had returned having changed memory;
  on clang++, the query's `get` branched on which storage it walks and was priced too
  high to inline. Both are fixed, the second in all three halves alike, and `ecs` was
  1.14× and 1.09×. Since r137 `#[inline]` inlines every call, and with the library's query
  and storage methods written `#[inline]` it is 0.70× on clang++ and 1.02× on g++ (130 and
  127 ms, against 187 and 125). Against Rust, Dazzle is about half the time of the versions
  that keep the nested queries' shape, collecting and `Cell`s (241 ms each), and 1.13–1.16×
  the one written as index loops with `get_disjoint_mut` (113). On 2026-12-06 its library
  moved to one query for any number of components (T-0301), which C++ and Rust do not have.
  It first cost 1.35× the time of the two-component one it replaced; the query now reads the
  walked storage's entities straight, and gcc unswitches the loop on which storage that is,
  as clang already did, which put it back level
  ([T-0436](../../docs/tasks/T-0436-ecs-query-over-pack-costs-1.md)).
- **`json`** (added 2026-11-14, T-0173) is 0.92× its C++ half on clang++ and 1.01× on g++
  (2026-11-17, at r140), where T-0225, what kept it behind, was closed: the g++ side went
  from 1.05× to 1.00–1.01× with r137, when `#[inline]` began to inline every call
  ([`HISTORY.md`](HISTORY.md) shows the step), and its peak memory is 185–187 MiB against
  180, the regions' chunks. Before that it was 0.96× and 1.06×,
  since a float's text is `std::to_chars`' own where that is already D-0101's (T-0225), a
  check's location a constant (T-0220) and a union built in place (T-0231), all
  2026-11-16; it was 0.99× and 1.07× after values moved by default (r135, T-0235), and 1.06×
  and 1.13× before that, the furthest behind. It was 1.70× and 1.91× when added, and 1.08× and 1.21× until
  2026-11-15, when its gap and `raytrace`'s were measured not to be the cost of safety:
  with every bounds check and panic compiled out of the generated C++, and the flags that
  define overflow, aliasing and endless loops reversed, neither ran faster on either
  compiler ([T-0234](../../docs/tasks/T-0234-what-kept-json-raytrace-behind-c.md)). What
  was found instead, with what each is worth, is in that task; two were fixed with it, a
  pushed element moved once less and g++'s limit on how far a whole program may grow by
  inlining. Part of what is left is the benchmark's own: this half writes through
  reflection and the C++ half's writer is by hand. Since 2026-11-16 the reflective writer
  works out how to write each type once, from the type table, its keys quoted and its tags
  read, rather than by the type's name, each field's tag and each list's field names for
  every value: its own instructions halve, and `json` is 0.93× on clang++, from 0.96×, and
  1.06× on g++, where the inliner then kept `String::push_str` out of line elsewhere
  (T-0225). On the way before that: `{}` writes a float's
  shortest digits through `std::to_chars` (r130, D-0101), where it was `snprintf("%g")`; a
  moved-from local that nothing can see is not reset, and `let v = f() or return` names the
  value where it is; `List` starts small; and a `^mut Allocator` is one word (r132,
  D-0103, [T-0228](../../docs/tasks/T-0228-one-word-allocator-handle-in-string.md)), so
  `String` and `List` are 32 bytes where they were 40: that took it from 1.15× and 1.32×,
  and its peak memory from 236 MiB to 208 against C++'s 181. A `List` moving its elements
  as bytes and starting with room for 2 (r134, D-0105) took that to 196 MiB in the same time.
  What is left is in
  [T-0225](../../docs/tasks/T-0225-what-keeps-json-behind-its-c.md). Its writer goes through
  reflection and its reader is written by hand on both sides, since safe code cannot build a
  `String` at a raw address.
- **`generics`** (added 2026-11-17, T-0075) asks what Dazzle's own monomorphization
  (spec §8.4, §8.6) costs against C++ templates. At run time nothing: 0.85× its C++ half on
  clang++ and 0.93× on g++, at the same peak memory, as expected of two halves that both
  end as concrete code; not broken down further. At build time, a release build from clean
  is 1.27 s against 0.89 on clang++ and 1.17 against 0.91 on g++, and a debug one 0.58
  against 0.38 and 0.72 against 0.47. Dazzle's own phases are 112 ms of it, where `json`'s,
  777 lines against these 560, are 75: the difference is mostly making the instances, six
  maps and six sorts with their `List`s, not measured apart. The rest is the C++ compiler given what Dazzle made, 12,000 lines of
  instances (`generics.inst.cpp`, `std`'s `List` of each node and key type included) where
  the C++ half is 375 lines its compiler instantiates itself. After a one-line change
  Dazzle is ahead, 0.21 s against 0.38 in debug and 0.65 against 0.88 in release, since only
  the program's own C++ is compiled again. Writing it found one compiler bug: `&a < b` with
  `b` a `&T` and `T` a number emitted the left `&` as a pointer, which no C++ compiler took.
- **`frame`** (added 2026-11-18, T-0120) is the program owner arenas need: a draw list
  emptied all at once every frame, holding values that own memory. With every label and
  trail on the heap, as both halves had them, Dazzle's was 1.04× its C++ half on clang++ and
  1.19× on g++ (Debian clang 19 and GCC 14, 2026-11-18). The compiler now builds them in an
  arena the renderer keeps, reset when its list is cleared, and it is **0.76× and 0.96×**,
  at the same peak memory. The C++ half could do the same only if asked
  (`std::pmr::monotonic_buffer_resource`); Dazzle chooses it with nothing written. Skipping
  the elements' drops on reset, measured by hand, would be a further 4–6%
  ([T-0120](../../docs/tasks/T-0120-owner-arenas-for-containers-cleared-all.md)).
- **Build time: 1.7–2.9 s for Dazzle against 0.3–0.5 s for C++.** Dazzle's own phases,
  from reading the manifests to emitting the C++, take about 35 ms of it. Importing
  `stdlib.h` with libclang, which the standard library does for every program, takes
  about 380 ms ([T-0101](../../docs/tasks/T-0101-every-build-imports-stdlib-h-with.md)).
  The rest is the C++ compiler, 1.3 s with clang and 2.1–2.4 s with g++, because the
  standard library's C++ is compiled again in every build
  ([T-0102](../../docs/tasks/T-0102-standard-library-c-compiled-again-in.md)).
