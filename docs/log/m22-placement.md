# M22: placement finished

What §14.6 still said was "not yet" when 0.3 was planned: owner arenas (T-0120), frame
regions (T-0139), result placement for `virtual` methods (T-0141), more skipped drops
(T-0147), by-value parameters across modules (T-0142), a list in a region growing in place
(T-0201), and a memory budget or no heap (T-0143). The user moved them into 0.3 on
2026-11-18, as M22 (spec §19).

## Memory against Rust: `realloc`, libstdc++, and a parallel benchmark (2026-11-28)

With Rust halves for every program, Rust used less memory on six of eight. Two causes were
Dazzle's:

- **Large growth held both blocks.** Neither the heap nor a region's large blocks ever
  called C's `realloc`: they allocated, copied and freed. `realloc` grows a large block by
  moving its pages, so only one is resident. Both use it now, except under memory tracking,
  which moves every block to poison the old one (T-0131). `expr`'s 2.95 million tokens:
  140 to 110 MiB, and 126 to 118 ms. `tests/run/large_growth` grows three lists in one
  region turn and turn about, so a block moves with neighbours in the region's list on both
  sides.
- **libstdc++ for one symbol.** Thread statics registered through `__cxa_thread_atexit`.
  The runtime calls glibc's `__cxa_thread_atexit_impl` itself, which, unlike a pthread key,
  runs on the main thread too, and the link ends with `-Wl,--as-needed` on Linux. A hello
  world: 3.4 to 1.2 MiB, `libc` alone.

What is left of `expr`'s gap is its Rust half's 24-byte token against 32 here and in C++.
`nbody` joined the suite, the one that runs on every core.

**ECS ran 9% slower with clang** (132 to 145 ms, measured alternately). It executes the
same instructions, to 1 in 2.7 million, and makes almost no reallocations; the build without
the `std` change is as fast as before, and limiting `realloc` to blocks past 128 KiB did not
help. So it is where the code and data land, not more work; not broken down further, with
`perf` locked on the measuring machine.

**libstdc++ is still loaded** where a program needs it otherwise: `operator delete`, which a
`virtual` struct's destructor names (the ECS), and a guard for a dynamically initialised
static (`frame` with clang).

## 2026-11-18: `frame`, the program owner arenas need

T-0120 had waited for a program with a container of owning values emptied every frame:
everything in `examples/` and the benchmarks held plain data. `tests/bench_programs/frame`
is one, as a whole-program benchmark pair with a C++ half: a renderer's private
`List<Command>` emptied by `begin` and refilled with about 5,000 commands a frame, each
owning a formatted `String` and a `List<Point>`. Writing it needed a tie on `Renderer`
(`tie @commands = m_commands@items, m_commands[*]`) for its `kills` clauses, as the
diagnostic's help said.

`dz placements` puts both on the heap, "stored in `renderer` on every pass of a loop". Its
timings, and those of the same program patched by hand to build them in an arena the
renderer owns, were left to the user's Linux machine; T-0120 has the method.

## 2026-11-18: what an owner arena would gain, measured

On the Linux machine, `frame` is 1.04× its C++ half on clang++ and 1.19× on g++ as
generated. Patched by hand so the label and trail are built in one `ScopeArena`, dropped and
made again when the renderer's list is cleared, it is 0.74× and 0.95×: 0.71× and 0.80× the
time of the heap build, and 0.76× and 0.77× its instructions, at the same peak memory.
Skipping the drops too (T-0118's rule) is a further 4–6%. So the allocator is the gain and
skipped drops the smaller step after it. The table, and how the patched builds were made
with `dz build --release`'s own commands, are in T-0120.

## 2026-11-18: owner arenas, built for `frame`'s case (T-0120)

The user described what they expected the compiler to do: place the label and trail in the
loop's region, then, seeing they move into the renderer, directly in the commands' region,
which lives where the renderer does; on any path, since an `if` may move a value on only
one branch. The general questions (many small owners, sizing, a region shared by several
containers) wait until a program needs them.

Built that way. `dz_flow/src/arenas.rs` finds the fields that keep an arena: a private
`List` of owning values that its struct's own bodies only read, `push` and `clear`. The
proposer places a value stored into such an owner, a local of the caller's, in its arena,
unless the owner is used between building the value and storing it, or lent `&mut`, either
of which could reset the arena under it; the region check is told each arena site's
container and lets the value go nowhere else. `std`'s new `OwnerArena` lives in memory from
the owner's allocator and keeps its chunks on reset. In C++ it is a hidden `ArenaSlot`
member before the field, made on first use, reset after `clear()`, moved with the field.

`frame` went from 1.04× and 1.19× its C++ half to **0.76× and 0.96×** (clang++, g++), at
the same peak memory: within 2–3% of the hand patch, so reading the arena at run time costs
little. A caller in another module, other containers, locals and skipped drops on reset are
left for when a program needs them (T-0120 lists them).

One thing seen on the way, not changed: a struct local whose function returns one of its
plain fields (`return r.drawn`) keeps the heap, "outlives `…`", at HEAD as now, where the
same struct in `main` gets the region.
