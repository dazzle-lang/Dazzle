---
id: T-0315
title: A scope region that allocates nothing still costs its set-up and its test
milestone: M22
status: done
kind: feature
area: ownership
---

Found by [T-0312](T-0312-roguelike-under-sanitizers-its-memory-over.md), 2026-11-29, measuring
the roguelike's frame loop (`tests/bench_programs/roguelike_frames`).

**Where the code is**

| Piece | Where |
|---|---|
| The region declared first in its block, `ScopeArena _dz_regionN{};` | `block_from` in `dz_cpp/src/lib.rs` |
| The region's fields, its vtable pointer first, and its `Drop` | `dz_project/src/std/memory/scope_arena.dz` |
| Which blocks get a region | `place_with` in `dz_flow/src/placement.rs` |
| Release builds link with LTO, so `~ScopeArena` is inlined already | `crates/dz/src/toolchain.rs` (`-flto=auto`, ThinLTO for clang) |
| The measurement | `tools/bench_regions.py roguelike_frames`; callgrind as below |

**What it is.** The window draws each cell's glyph through

```dz
fn glyph(ch: char, at: Point, color: rl::Color) {
    let text = format!("{}", ch)
    rl::DrawText(text.as_cstr(), …)
}
```

and `dz placements` gives `text` the region of `glyph`, its drop skipped. One character fits
in `String`'s inline storage (T-0156), so the region never allocates: of the frame loop's
102,239 heap allocations over 2,000 turns and 8,000 frames (`DZ_REGIONS=0`), none is a
glyph's. Under callgrind (`roguelike_frames 2000 4`, `--release`):

| | clang++ | g++ |
|---|---:|---:|
| instructions, heap only | 2,286 M | 2,336 M |
| instructions, regions | 2,070 M (−9.5%) | 2,364 M (+1.2%) |
| `glyph`'s own cost, regions against heap | +5 a glyph (not inlined) | +19 a glyph (inlined into `draw_map`) |

Read in g++'s code for `draw_map`: the region costs five stores to set it up (the vtable
pointer and four zeroed fields), then a load and test of `m_chunk` and of `m_large` when it
ends, about 12 instructions, where the heap build's drop of the same `String` is one test of
its inline flag. The rest of the 19 is register pressure in the larger loop body. The
release in between, the chunk walk with its calls to `free`, is inlined too and never runs.

**Tried and not it (2026-11-29):** `#[inline]` on `Drop for ScopeArena`, testing both fields
and calling an out-of-line `release` only when either is set. No change: g++ 2,363.6 M to
2,367.1 M instructions, clang++ 2,069.9 M to 2,062.6 M. A release build links with LTO,
so the destructor was inlined already; reverted.

**Why it matters, and how much.** A scope region is meant to cost nothing unless it is
used. Here it costs about a dozen instructions per call that opens one and never uses it,
1.2% of the whole loop under g++. That is small, and it waits until a program shows it
more.

**What it would take.** Compiler or library work, no language change. Some ways:

1. **Fewer stores at set-up.** The vtable pointer is a constant for a `ScopeArena`, and
   only `m_chunk` and `m_large` decide what the drop does: `m_used` and `m_cap` need no
   value until the first chunk.
2. **One field to test.** A region whose drop reads a single word (a chunk list that also
   holds the large blocks, or a flag set by the first allocation) tests once.
3. **No region where no site can allocate.** Placement knows each site's type, not the
   length of the text, so this would need `format!` of one `char` to be known to fit. Narrow.

Measure with `tools/bench_regions.py roguelike_frames` and callgrind, on both compilers.

## Done (2026-12-01): options 1 and 2

T-0334 gave more blocks a region (a block's temporaries), so by then g++'s regions build
of `roguelike_frames` ran 2.5% more instructions than its heap build, not 1.2%. In g++'s
`draw_map` an unused region cost seven instructions to set up, then a test of `m_chunk`
that jumped to a block moving four registers back before testing `m_large`.

`ScopeArena` no longer has `m_large`. Its large blocks are listed from its current chunk's
header, a third word (`SCOPE_HEADER` is 32), which `grow` carries to each new chunk, and a
region takes a chunk before its first large block if it has none, so it holds a chunk
whenever it holds a large block. Its drop tests `m_chunk` alone and calls `release` only
when it is set. An unused region is now three stores and two address loads to set up, and
a load, a test and a branch to end, with nothing moved. Large blocks keep their own
alignment bound, `SCOPE_LARGE_ALIGN` (16), which `is_large` read from `SCOPE_HEADER` before.

Callgrind, `roguelike_frames 2000 4`, `--release`:

| | clang++ | g++ |
|---|---:|---:|
| heap only | 2,120.3 M | 2,335.1 M |
| regions, before | 1,957.2 M | 2,392.9 M |
| regions, after | 1,938.1 M (−1.0%) | 2,371.3 M (−0.9%) |
| g++'s `draw_map` (heap 530.0 M) | | 592.6 M → 564.5 M |

`astar`, `words` and `expr` at their quick sizes, clang++: 24.54 M → 24.53 M, 63.16 M →
63.16 M, 62.11 M → 61.08 M. `tools/bench_regions.py` on both compilers: every peak within
10% of the heap's, the loop flat.

**Left, on purpose.** g++'s regions build of this one program is still 1.5% above its
heap build: the three stores are the vtable pointer every `ScopeArena` carries for the
`Allocator` it is handed out as, `m_chunk`, and the zeroed `m_used` and `m_cap`, which a
Dazzle field must have (§6: no uninitialised memory). Option 3, no region where no site can
allocate, would need `format!` of a `char` known to fit inline; still narrow, not taken.
