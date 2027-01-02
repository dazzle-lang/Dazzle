---
id: T-1640
title: A sum that overflows stops a debug build
milestone: none
status: done
kind: design
area: language
filed: 2027-01-01
---

**Built (r567), not as it was first settled.** What it costs in a release build, below, was put to the owner: "ok yes, release has no overflow, the performance
degrades a lot". So a sum that does not fit its type stops every build but `--release` and `--shipping`, which wrap as they did; `[build]
check_overflow = true` has them stop too, for the whole program in its own manifest and for a module's own code in a dependency's. A sum of constants is an error in every
build (T-1639). D-0063 has the rule and whose code a sum is.

| What | Where |
|---|---|
| where a sum is checked | `stops_at_overflow` in `crates/dz_c/src/lower/operators.rs`; `Gen::checks_overflow` |
| the check, in C | `DZ_SUMS` and after in `crates/dz_c/src/runtime/dz_rt.h`, `dz_panic_overflow` in `start.c` |
| the check, by Cranelift | `sum_of` in `crates/dz_clif/src/lower.rs` |
| the setting | `BuildConfig::check_overflow`, `crates/dz_project/src/lib.rs` |
| the tests | `crates/dz/tests/overflow.rs`, `tests/run/overflow`, `tests/run/overflow_engine` |

**What was found on the way.** Every program of `tests/run` and of the bench suite, the examples and the eight bindings, tests and examples, were run in a debug build. No sum
that stopped was a mistake: each was a hash, a random number or a checksum that is meant to wrap, in `std`, the bench programs, the roguelike's `rng.dz` and some programs of
`tests/run`, and says so now. In the bindings nothing stopped.

- **An edit took longer to reach a running program**, 20 ms of 256 in fifty modules: a debug build had a constant for the place of each sum, and every reload puts them
  all in the object. Now it has one for each function, a row for each place, and those of `std` are shared by a generic's instances. The time is what it was: 359 ms from
  the save to the running program in fifty modules before and 361 after, 117 and 118 ms to build the 40-line raylib program again.
- **`wrapping_add` and its like were calls of helper functions**, which `std`'s hashes now made by the thousand. They are written as a release build's `a + b` is. Each program of
  the bench suite, built with `--release` before this task and after it, has the same instructions, one for one (clang on Windows). `bench_ab` had `json` 4 to 9% slower in three
  runs of three, and it is the machine: the two `json.exe` are the same bytes in every section, code, data and where each function is (only the symbol table, which is not
  loaded, is 36 bytes longer). Run on their own, in a new order each round, with a copy of each under another name, 110 runs each: 169.3 and 170.6 ms before, 169.0 and 170.8
  after. `bench_ab` again with 41 runs a side: the new one 5% faster twice, and with the sides swapped 7% and 1% faster. The compiler from before against itself, seven times: from
  0.974x to 1.050x.
- **A loop of nothing but wrapping sums lost what keeps it alive** under `cl.exe`, since `wrapping_add` was taken for a call with an effect (`effects.rs`).
- On the web a sum stops the page, in a `parallel for` too, with what `dz run` says.
- Two threads that panic at once write over each other's lines, as they did before (T-1653).

Not run on Linux or macOS here.

What follows is the task as it stood.

**The owner settled it, 2027-01-01**, if the cost is small: "overflows should be errors. I think on game dev that is the way to go", and yes, in the released game too. It reverses D-0063, by which every overflow wraps, in every build.

**What is to be.** `+`, `-`, `*` and unary `-` of an integer whose result does not fit stop the program, as an index out of bounds does: a message that names the operands and the line, in every build, on every target, the web too. Code that wraps on purpose says `wrapping_add` and its
like.

**First the cost is measured**, and nothing of the language changes before the owner has the table. Every bench program built `--release` with a check on `+`, `-`, `*` and unary `-` of every integer type and without, with `std`'s own intended wraps left out: time, and the size of what is
built; a debug build's too. On a quiet machine, and it is said how the numbers were got.

- Every program within 3%, this repository's limit for a loss on Windows: it is built, as one task.
- Any program over that: nothing is built, and the owner is told which, and what could bring it down: a check the C compiler can drop, for a loop's counter and an index already in bounds; one cold stop for a whole function.

**What relies on wrapping** is listed with the table: in `std` (`hash_combine` and the hashes, the random generator, `String`'s and the maps' bit tricks), the examples and the bindings.

**Building it is**: D-0063 revised, §5.1, a §21 row, the constants of T-1639 with it, `std`'s own wraps written out, the examples, the website, and `dz fix` or a clear help for old code. What a module for an older Dazzle gets (T-0938, T-0939): that it keeps its meaning, or the
warning, and why.

**Left as they are**: `as`, shifts, and `MIN % -1`.

## `MIN / -1` stops the program too

**Settled by the owner, 2027-01-01**, with the rest of this task and under its 3% condition ("i think yes": unsure rather than firm, so a program that shows it to be a bad idea goes back to the owner). It is the one division whose result does not fit: `i32::MIN / -1` is 2147483648. Today it gives `MIN`, as the other overflows wrap (D-0094, point 5), and dividing by zero stops the program. Once `-MIN` stops it, which is the same sum, so does
`MIN / -1`: the reason it wraps today is that everything did. `MIN % -1` is 0, which is right, and stays.

| What | Where |
|---|---|
| the decision and the rule | `docs/decisions/D-0063-*.md`, §5.1, §16's "signed arithmetic wraps" |
| how C does it | `crates/dz_c/src/lower/`, the unsigned type and a cast |
| Cranelift | `crates/dz_clif/src/emit.rs` |

## Told to measure too (2027-01-01)

The bench programs are not enough: loops of plain integer sums can cost far more than 3%. A scan for the nearest enemy in `i64` over a list of units takes its Rust twin 666 ms, and 982 ms with `overflow-checks = true`, 47% more;
Dazzle takes 706 ms now. Why is to be found out (is it what is no longer vectorised?), and that program and ones like it are in the table. One whose sums are `f64` costs nothing (327 and 319 ms). Local: `C:/dzt/blood`, `dz_battle` and `nbody`.

## What it costs (measured 2027-01-01, on Windows)

Over 3% in most programs, so nothing is built and it goes back to the owner.

Each program was built by one compiler with the checks and by one without: `--release` with clang and with gcc, and as a debug build, by Cranelift. Each ran nine times, by turns (four in debug), with nothing beside it; the median.
The check is `__builtin_add_overflow` and its like, and the stop names the operands and the line. The wraps that `std` and the programs mean were written out first. From `battle_i32` on, the programs are loops of whole numbers written
for this, and `nbody_f64` is one with hardly any.

| Program | `--release`, clang | gcc | Debug build | Code: clang / gcc / debug |
|---|---|---|---|---|
| astar | 298 ms, +13% | +9% | +13% | +4% / +12% / +12% |
| double_buffer | 802 ms, +26% | +32% | +5% | +1% / +7% / +9% |
| double_buffer, run | 800 ms, +22% | +33% | +3% | +1% / +7% / +9% |
| ecs | 160 ms, +7% | +15% | +0% | +2% / +1% / +9% |
| ecs_frames | 241 ms, +13% | +37% | +2% | +4% / +2% / +10% |
| ecs_frames, fresh alone | 228 ms, +19% | +36% | +2% | +4% / +2% / +10% |
| ecs_frames, kept lent | 229 ms, +17% | +42% | +2% | +4% / +2% / +10% |
| ecs_frames, kept alone | 235 ms, +15% | +31% | +2% | +4% / +2% / +10% |
| ecs_frames, fresh buffered | 231 ms, +14% | +36% | +2% | +4% / +2% / +10% |
| ecs_frames, kept buffered | 220 ms, +16% | +37% | +2% | +4% / +2% / +10% |
| expr | 121 ms, +8% | +10% | +4% | +1% / +5% / +10% |
| frame | 216 ms, +11% | +14% | +2% | +3% / +10% / +10% |
| frame_systems | 2255 ms, +6% | +10% | +8% | +4% / +17% / +13% |
| frame_temps | 243 ms, +4% | +10% | -1% | +1% / +8% / +9% |
| generics | 618 ms, +4% | +3% | +4% | +5% / +9% / +11% |
| json | 160 ms, +10% | +6% | +8% | +1% / +6% / +9% |
| load_once | 110 ms, -8% | +9% | -4% | +4% / +11% / +8% |
| nbody | 274 ms, +8% | -4% | -2% | +2% / +10% / +9% |
| parse_then_build | 155 ms, +8% | +23% | -1% | +3% / +11% / +8% |
| raytrace | 554 ms, -0% | -2% | +3% | +2% / +6% / +8% |
| short_threads | 879 ms, -2% | +1% | -8% | +4% / +11% / +9% |
| words | 171 ms, +5% | +2% | +4% | +2% / +13% / +10% |
| server | 2337 ms, +10% | +7% | +6% | +3% / +10% / +11% |
| battle_i32 | 645 ms, +49% | +34% | -1% | +1% / +10% / +9% |
| battle_i64 | 667 ms, +46% | +34% | -4% | +1% / +10% / +9% |
| blur_tiles | 315 ms, +27% | +53% | -4% | +1% / +9% / +9% |
| count_cells | 103 ms, +7% | +37% | -7% | +0% / +9% / +9% |
| move_fixed | 149 ms, +22% | +16% | +21% | +1% / +9% / +9% |
| multiply_ints | 64 ms, 2.2 times | +85% | +50% | +1% / +10% / +9% |
| nbody_f64 | 319 ms, -0% | +1% | +19% | +1% / +9% / +8% |
| sum_damage | 50 ms, +47% | +33% | +38% | +1% / +9% / +8% |
| sum_scores | 46 ms, 5.0 times | 6.4 times | +39% | +1% / +9% / +8% |

What is within 5% is noise, and more than that for what ends in under 100 ms.

**Why.** Each sum gets an instruction of its own, `jo`, and the processor takes only so many branches at once. `battle`, the nearest enemy of 4000 units, was not vectorised before either: its loop is some 15 instructions for a unit, five of
them sums, and five `jo` more make it a half slower. A loop that was vectorised runs five times as long: `sum_scores` adds up a list, and neither compiler vectorises a sum that may stop.

**What brings it down, and not enough** (clang, eleven runs; every check is from a run of seven):

| Program | The same build twice | Every check | The stop says the line, not the numbers | `a` of `a + b` worked out from the result | That, and no check in `std` |
|---|---|---|---|---|---|
| astar | -1% | +8% | +9% | +10% | +2% |
| double_buffer | -0% | +21% | +2% | +2% | +2% |
| double_buffer, run | -1% | +19% | +1% | +1% | -2% |
| ecs | +5% | +10% | +6% | -7% | -21% |
| ecs_frames | -5% | +14% | +8% | +9% | +5% |
| ecs_frames, fresh alone | -0% | +17% | +13% | +14% | +11% |
| ecs_frames, kept lent | -5% | +16% | +9% | +10% | +1% |
| ecs_frames, kept alone | +2% | +17% | +15% | +17% | +10% |
| ecs_frames, fresh buffered | -3% | +20% | +20% | +17% | +13% |
| ecs_frames, kept buffered | -1% | +15% | +16% | +16% | +12% |
| expr | +0% | +1% | +5% | +1% | +5% |
| frame | +4% | -3% | +7% | +9% | +4% |
| frame_systems | +0% | +7% | +7% | +9% | -0% |
| frame_temps | +1% |  | +6% | +7% | +4% |
| generics | +0% | +8% | +3% | +3% | +5% |
| json | +1% | -0% | +3% | +2% | +0% |
| load_once | +3% |  | +4% | +20% | +9% |
| nbody | +1% |  | +3% | +8% | +4% |
| parse_then_build | +0% | -6% | -5% | +1% | -8% |
| raytrace | -0% |  | +0% | -2% | +0% |
| short_threads | -0% |  | +0% | +1% | -1% |
| words | +2% | -5% | +9% | +10% | +5% |
| battle_i32 | +3% | +47% | +54% | +56% | +53% |
| move_fixed | +3% | +25% | +5% | +26% | +26% |
| blur_tiles | +1% | +26% | +18% | +21% | +20% |

Part of the cost was keeping both numbers for the message. With one of them worked out from the result, `double_buffer` goes from a fifth slower to nearly the same. What is left is the `jo`, which only a proof that the sum fits removes, and
about a number read from a list there is none. Checks of 32 bits and narrower alone leave `battle` in `i64` as it was, and it is a half slower in `i32`.

**What relies on wrapping**, found by reading, and by running the 487 programs of `tests/run` with the checks:

- `std`: `hash_combine`; `HashMap`'s `tag_of`, `match_tag` and `first_byte`; text's `count_chars` and `ascii_case`; writing `i64::MIN`; SHA-256. Reading a number from text, `text.dz:317` and `:398`, takes `b - '0'` and then asks whether it is
  over 9: an ordinary thing to write, which a program's own parser does too. `Random` and `Rng` already say `wrapping_add`. `abs` of the most negative value, `pow` and `Atomic`'s sums say in their comments that they wrap.
- The examples: `roguelike`'s own random numbers. Of the other examples only those that the tests run were run.
- The bindings: nothing, by reading.
- The tests and the bench programs: each one's random numbers and checksum.
