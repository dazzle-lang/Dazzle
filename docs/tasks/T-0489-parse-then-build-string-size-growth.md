---
id: T-0489
title: "parse_then_build: String's size and growth against Rust's"
milestone: M22
status: done
kind: design
area: std
---

`parse_then_build` builds 2,000,000 small strings, 22 to 33 bytes, and drops them, then
2,000,000 more it keeps. In the suite run of 2026-12-08 (T-0485) Dazzle takes 220 ms with
clang and 250 with GCC, C++ 214 and 210, Rust 177; its peak is 210 MiB, C++'s 188, Rust's
171. Dazzle is level with C++ and both trail Rust, and the profile shows nothing broken: the
difference is how each language's string is laid out.

- Dazzle's `String`, as C++'s `std::string`, keeps text of up to 15 bytes inside itself,
  and is 32 bytes (two words of text or pointer and capacity, the length, the allocator);
  Rust's is 24 and keeps nothing inline. A `List<String>` of 2,000,000 is 64 MB against
  Rust's 48.
- A string grown past 15 bytes takes 32, then doubles to 64 when a 33rd byte comes; Rust's
  takes the 22 pushed, then 44. glibc rounds 64 up to an 80-byte chunk and 44 to 48.

This is a design question, not a fix: the inline text is what makes most strings free to
build (T-0156), and the allocator pointer is how a string knows where it is placed. Options
to put to the user, each measured on `parse_then_build`, `words`, `json` and `expr`:

- Grow the first heap allocation to what is needed, rounded to 16, rather than 32, then
  double (fewer bytes for a string that stops at 22).
- Keep the allocator out of the string where it is the global heap (a tagged pointer or a
  bit in the length), making it 24 bytes.
- Leave it: level with C++, and the inline text wins elsewhere.

## Measured, 2026-12-09

Linux, clang, `--release`, median of 5 runs alternating, peak the largest. Rows with the
heap had regions off (`DZ_REGIONS=0`), since the 24-byte prototype had no allocator at all
and was right only there; compare them with each other.

| `parse_then_build` | Time | Peak |
|---|---:|---:|
| Today | 0.229 s | 210 MiB |
| First block to need, a multiple of 8 | 0.218 s | 187 MiB |
| First block to need, a multiple of 16 | 0.229 s | 210 MiB |
| Heap, 32 bytes | 0.326 s | 209 MiB |
| Heap, 24 bytes | 0.325 s | 194 MiB |
| Heap, 24 bytes, first block to 8 | 0.261 s | 171 MiB |
| Rust | 0.18 s | 172 MiB |

`words`, `json` and `expr` do not move with the first block. 24 bytes took `json` from 164
to 151 MiB and 4% off its time, and `words` from 31 to 28 MiB. A multiple of 16 gives
strings of 22 to 31 bytes the same 32 as now, so only 8 helps.

**The first option is built** (the user's call, 2026-12-09): a long text's first block is
what it needs rounded to a word, then doubling.

**The 24-byte `String` is being tried** (the user's call, 2026-12-09, "worth the try"). The
prototype above left the allocator out, which only a heap-only build can. The first one that
kept it, measured below, kept a heap string's allocator as a zero and a region's in a word in
front of its text. Linux, clang, regions on, median of 9 runs:

| Program | Today | First block | 24 bytes and first block |
|---|---:|---:|---:|
| `parse_then_build` | 0.223 s, 210 MiB | 0.215 s, 187 MiB | 0.223 s, 172 MiB |
| `words` | 0.121 s, 31.4 MiB | 0.121 s, 31.4 MiB | 0.115 s, 29.1 MiB |
| `json` | 0.129 s, 169 MiB | 0.132 s, 168 MiB | 0.125 s, 150.5 MiB |
| `expr` | 0.094 s, 86.5 MiB | 0.093 s, 86.6 MiB | 0.090 s, 85.7 MiB |

What the prototype found on the way, each a rule the compiler keys on `String`'s shape:

- **Placement looks for a field typed as an allocator** (`holds_allocator` in
  `dz_flow/src/placement.rs`). With the allocator in a `usize`, no string was placed in a
  region and every one went to `malloc`, 45% slower. The third word is typed
  `^mut Allocator` and read as a word.
- **A region skips a drop that calls nothing but `free`** (`Frees` in
  `dz_flow/src/release.rs`). A drop calling the string's own helpers ran 2 million times in
  `parse_then_build`, 10% slower. The drop reads its fields in place.
- **The length in the text's last byte, as `libc++` keeps it,** cost `words` 30% in its
  counting loop: a byte written into the text could be that one as far as C can tell, so
  every `push` read it back from memory. In the third word it is a field of its own, as
  `m_len` was.

What was left after that, and how it ended:

- **`parse_then_build` was 4% slower than the first block alone**, level with today: a
  region's long string paid the word in front of its text (32 bytes, then 56, where the
  first block alone takes 24, then 48). Callgrind: 933 million instructions against 894.
- **A zero for the heap broke `#[no_heap]`.** Code that grew a string named
  `Allocators::Global` for it, so a `#[no_heap]` function growing a string lent from
  anywhere was refused (DZ0437), and one keeping only the region branch would grow a lent
  heap string unseen. **What landed: every long text keeps its allocator in the word in front
  of it**, as a `Box` does (D-0104), the heap's too, and a short string keeps the heap's
  real pointer. No code in `String` names the heap. The `#[no_heap]` check follows an
  allocator's root through arithmetic as it did through casts, so one read from
  `m_store[0] - 8` roots at the string, and a lent heap string is refused as on master.
- **It is 64-bit only.** A short string's length rides in the allocator's top byte, above
  any address a 64-bit process is given on x86-64 and on ARM64 without memory tagging
  (Android's MTE tags the top byte of heap pointers; an allocator is a static or a region,
  not a heap pointer). A 32-bit `usize`, the web's, has no spare byte. **The user's call,
  2026-12-09: a 32-bit target keeps today's four-word `String`**, 16 bytes there, chosen by
  `#if POINTER_32` (T-0499) from a file of its own.

What landed, as the user settled it:

| | Words 0, 1 | Word 2 |
|---|---|---|
| Short, up to 15 bytes | the text and its zero | the length in the top byte; the allocator below |
| Long | the pointer; the room | the length, with the top bit set |

A long text's block starts a word before it, with its allocator. Linux, clang, regions on,
median of 9 runs, against `master` with the first block:

| Program | First block | 24 bytes |
|---|---:|---:|
| `parse_then_build` | 0.214 s, 186.9 MiB | 0.204 s, 172.4 MiB |
| `words` | 0.120 s | 0.114 s |
| `json` | 0.130 s, 168 MiB | 0.125 s, 150.9 MiB |
| `expr` | 0.094 s | 0.091 s |

Not measured yet: Windows, at the next Windows run. The debug check on what a `List`'s
elements own (`elements_guard`) missed a block reached through a pointer one word past its
start, a headed string's and any `Box`'s; the tracker's `scan` now finds those too.

**The same question for the containers** (the user's call, 2026-12-09, "see how it behaves
on other things such as List, Map"). `List` is 32 bytes (data, length, room, allocator) and
Rust's `Vec` 24; `Deque` 40; `HashMap` 56 (three arrays, each its own allocation, the length,
the slots, the growth left, the allocator), Rust's 32 and its hasher.

A ceiling first, as for `String`: a `List` with no allocator at all, on the branch
`proto/t0489-list24-heap` (local), right only with regions off; both builds have the 24-byte
`String`. Linux, clang, median of 5:

| Program, regions off | `List` 32 bytes | `List` 24 bytes |
|---|---:|---:|
| `json` | 0.173 s, 152.6 MiB | 0.165 s, 137.6 MiB |
| `game_frames` | 7.140 s, 13.1 MiB | 7.196 s, 13.1 MiB |
| `frame_temps` | 0.230 s, 13.1 MiB | 0.234 s, 13.1 MiB |
| `frame_systems` | 3.657 s, 17.8 MiB | 3.682 s, 17.8 MiB |
| `parse_then_build` | 0.263 s, 171.3 MiB | 0.262 s, 171.2 MiB |
| `words` | 0.118 s, 28.2 MiB | 0.119 s, 27.8 MiB |
| `expr` | 0.121 s, 85.9 MiB | 0.120 s, 86.5 MiB |

Only a tree of small lists gains: `json`'s node is a union of a `String` and two kinds of
`List`, so the `List` sets its size. A `List` that keeps its allocator outside itself, as
`String` does, is more than `std`:

- **No spare bit.** A long `String` has one to say its block has an allocator word in front;
  `List`'s hot path is `m_len == m_cap`, so either every block, the heap's too, carries the
  word, as a `Box` does (D-0104), or the bit costs a mask on every `push`. A list with no
  block yet would keep its allocator in `m_data`, read only when `m_cap` is zero.
- **The compiler finds placed types by an allocator field** (`holds_allocator`), and reads a
  container's home by following fields to `m_allocator` (`home_path`, D-0097, used by
  `home_placement` and `arena_placement` in `dz_c/src/lower.rs`). Both would have to ask
  the type instead: a type is placed when its constructor reads `#placement`, and its home
  is a method.

**Not now** (the user's call, 2026-12-09: "Not now, String only"): the containers keep
their allocator field; T-0489 is the 24-byte `String` only.

`HashMap` was not measured: no benchmark keeps many maps. Its three allocations per growth,
where one block would do, are a speed question of their own.

## Where the code is

| What | Where |
|---|---|
| `String`, 64-bit | `crates/dz_project/src/std/text/string.dz` (`#if POINTER_64`; `make_room`, `grow_long`) |
| `String`, 32-bit | `crates/dz_project/src/std/text/string_32.dz` (`#if POINTER_32`) |
| Both checked for ownership | `crates/dz_driver/tests/std_ownership.rs` (host and web) |
| `#if` in the editor after a parse error | `crates/dz_driver/src/lib.rs` (`unparsed`, before `dz_macro::expand`) |
| `#if` in the resolver's, checker's and ownership tests | `dz_driver::cfg::strip`, before `join_methods` in `crates/dz_{resolve,check,flow}/tests` |
| `#[no_heap]`'s roots through arithmetic | `crates/dz_flow/src/no_heap.rs` |
| A block a word before its pointer | `crates/dz_project/src/std/memory/tracker.dz` (`scan`) |
| What the compiler keys on `String`'s shape | `holds_allocator` in `crates/dz_flow/src/placement.rs`; `Frees` in `crates/dz_flow/src/release.rs` |
| The benchmark | `tests/bench_programs/parse_then_build` |
