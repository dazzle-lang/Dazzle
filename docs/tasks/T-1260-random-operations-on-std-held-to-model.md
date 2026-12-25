---
id: T-1260
title: Random operations on the standard library, held to a model in Python
milestone: M12
status: done
kind: feature
area: testing
filed: 2026-12-25
---

`tools/fuzz_mix.py` compares the C compilers with each other, so what all of them get wrong passes: a sort that
puts an element in the wrong place, a number written with the wrong last digit, a rotation a little off.
The library's own answers were held only to what each test's author thought of.

`tools/fuzz_std.py` does things to the library at random and says from Python what each should give:

- **containers**: `List`, `Deque`, `HashMap`, `HashSet`, `BinaryHeap`, `BitSet`, `SlotMap`, `TypeMap`, against
  `list`, `dict` and `set`, their elements numbers, `String`, `Box`, `List`, structs that own memory, and `Loud`,
  whose `drop` counts. The count of those alive ends every line, so a value dropped twice, late or never shows at
  the operation that did it. Growth, one element and none, removal while walking, iterators through `filter`,
  `map` and `indexed`, and the indexes and lengths that must panic, at the line that passed them;
- **text**: `String`, `str` and its bytes, one to four bytes to a character;
- **numbers**: every width written and read, with the limits, NaN, infinities, subnormals and malformed text,
  integer arithmetic at the edges, the `f32` and `f64` methods, easing curves;
- **vectors, quaternions, matrices**: against `f64` sums, within five millionths of the size of what went in.

**Done** (2026-12-25). A program is 34 cases; it runs on TCC with `--track-memory`, and on one of clang with
AddressSanitizer, the same without regions, gcc and cl in turn. `--all` runs each on every one.

What it found: T-1261, T-1264 and T-1265. A hundred programs take a few minutes on a machine that has other work, most of it gcc and cl; about a
minute was the aim. What it does not write, because the language has no such thing: `sort` and a binary
search of a slice, and `^` in a format, which are asked of `List` and of `<` and `>` alone.

## Where the code is

| What | Where |
|---|---|
| the elements, and how a value is printed | `PRELUDE` in `tools/fuzz_std.py` |
| each kind of case, by name | the `*_case` functions, listed in `FAMILIES` |
| what is right within a tolerance | `Near`, `Mixed`, `TOLERANCE` |
| a program built, run and compared | `verdict`, `compare` |
| the compilers and their flags | `CONFIGS` in `tools/fuzz_mix.py`, which it shares |
