---
id: T-0489
title: "parse_then_build: String's size and growth against Rust's"
milestone: M22
status: open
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
prototype above left the allocator out, which only a heap-only build can, so its numbers
are a ceiling. The layout to try keeps it:

| Words | Short text, up to 15 bytes | Long text |
|---|---|---|
| 0, 1 | 15 bytes of text; byte 15 is `15 - len`, so a full one ends in its zero | the pointer; the capacity, its top bit set for "long" |
| 2 | the allocator | the length |

A long text on the global heap needs nothing more (a bit in the capacity says so); one in a
region keeps its allocator in a word in front of its text. `byte_len` gains a branch on
short or long. Byte 15 is the capacity's top byte only on a little-endian target, which
every target is (x86, ARM, wasm). On 32 bits it is 12 bytes with 7 inline. To measure with
regions on, against today and the first option, before the user settles it; nothing of it
is committed until then. `List` keeps the same fourth word, so the question follows it.

## Where the code is

| What | Where |
|---|---|
| `String` | `crates/dz_project/src/std/text/string.dz` (`make_room`, `STRING_INLINE`) |
| The benchmark | `tests/bench_programs/parse_then_build` |
