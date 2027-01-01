---
id: T-1640
title: Overflow stops the program, in every build
milestone: none
status: open
kind: design
area: language
filed: 2027-01-01
---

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
