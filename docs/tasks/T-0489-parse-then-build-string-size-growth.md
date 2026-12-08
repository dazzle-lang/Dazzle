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

## Where the code is

| What | Where |
|---|---|
| `String` | `crates/dz_project/src/std/text/string.dz` (`make_room`, `STRING_INLINE`) |
| The benchmark | `tests/bench_programs/parse_then_build` |
