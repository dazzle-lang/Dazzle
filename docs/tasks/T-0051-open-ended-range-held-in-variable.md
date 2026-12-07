---
id: T-0051
title: An open-ended range held in a variable
milestone: M12
status: done
kind: bug
area: codegen
where: `crates/dz_c/src/lower.rs`, `for_loop`; `crates/dz_check/src/check.rs`, `ExprKind::Range` and `endless_head`; `crates/dz_parse/src/expr.rs`, the two range arms
---

**Done 2026-12-07 (r219).** All three parts are built.
- **`for i in a..` counts in C.** The C backend refused it as not built yet; the line below
  that said it "still works" was true of the C++ backend only. It is a loop with no
  condition, and its step panics at `MAX` and is `i++` below it. First built wrapping, as
  `+` does; the user's call on 2026-12-07 was to panic instead, since a wrapped count
  starts again silently, the risk a `for` that reads as ending hides best.
- **Held anywhere else, a range with no end is refused (`DZ0913`).** That covers a `let`,
  an argument, `indexed()` and a `parallel for`. The checker allows one only as the `for`
  head itself (`endless_head`), and cuts go through `slice_range`, so they never reach
  that check. A range with no start, `..4`, is unchanged: it is also how `..xs` spreads.
- **A range ends with its line.** The lexer writes no terminator after `..`, so the parser
  reads the file (`line_ends_after_current`), and `open_range_ended_line` ends the
  statement there too.

Tests: `tests/run/open_ranges` (the loop, `continue`, cuts),
`an_open_range_panics_past_its_largest_value` in `dz`, the
`typed`/`typeerrors` pair (`endless_counts`; `endless_held`, `endless_indexed`), and
`a_range_ends_at_the_line_end` in `dz_parse`. Whether a range value may ever have an
optional end is still left until a program needs one.

**What was wrong (found 2026-12-05).** The C++ output refused an open-ended range used as
a value with `DZ0801`, "an open-ended range outside a `for` loop". The C output does not: it
lowers a missing end as `0` and compiles the program. So this runs and prints only `done`,
where it should print 3, 4 and 5:

```dz
let r = (3..)
for i in r {
    if i > 5 { break }
    println!("{}", i)
}
println!("done")
```

`ExprKind::Range` in `crates/dz_c/src/lower.rs` builds the range's struct from
`start.map_or(Expr::raw("0"), …)` and `end.map_or(Expr::raw("0"), …)`, so `3..` held in a
variable is `3..0`, and `..4` would be `0..4` (right only by luck). A silent wrong answer
where there was an error is a regression from the deletion of the C++ output (T-0342), and
should be refused again first: either in the checker, which is where the user should hear
it (with a span and a help, not `DZ0801`), or at the least in `dz_c`.

**Also met:** `let r = 3..` at the end of a line takes the next line as its end: followed by
`println!("x")` it is `DZ0501` "range bounds differ: `{integer}` and `void`", spanning both
lines. The parser should end an open range at a newline, as it ends a statement.

**What was thought to still work** (true of the C++ backend; with the C backend the `for` was refused until this task). An open-ended range written directly where its missing end is known:

```dz
for i in 5.. { … }                      // the loop counts from 5
let tail = xs[3..]                      // the slice knows the length
```

**Why holding one is not built.** A range value holds two ends, so there is nothing to put in
the missing one, and the two plausible sentinels are both wrong: `T::MAX` makes
`for i in 3..` a loop that terminates (it should not) and makes `xs[3..]` depend on the
element type, and a nullable end makes every range pay a branch per step for a case that is
decided at compile time.

**Why it matters.** Less than most M12 rows: the two places an open-ended range is actually
useful — counting up forever and slicing to the end — both work. What does not is passing one
as an argument, which is what you want for a function taking a range to slice with — today
such a function needs two parameters or an optional.

**What it would take**, after the refusal is back. Either three range types (`Range`,
`RangeFrom`, `RangeTo`) with `for` and indexing accepting any of them, which is Rust's answer
and means three types where the source has one piece of syntax; or one range with an
optional end and the branch paid only by code that holds a range as a value, the `for` head
keeping its current direct lowering. The second keeps the type count down and the common
path free, and is probably the one to build — but it is a decision about what `std` exposes
and what a valid program is, so it wants the user's view first (a §21 row).

**Decided 2026-12-06 (the user):** **restore the refusal now** (the silent `3..0` is a regression), and end an open range at a newline. Whether a range held as a value may have an optional end is left until something needs it.

## Where the code is

| What | Where |
|---|---|
| `for i in a..` in C | `crates/dz_c/src/lower.rs`, `for_loop`, the `None` arm of its `(cond, step)` |
| The refusal, `DZ0913` | `crates/dz_check/src/check.rs`, `ExprKind::Range`; `endless_head` set in `for_stmt` |
| A range ends with its line | `crates/dz_parse/src/expr.rs`, both range arms; `open_range_ended_line` in `lib.rs`, used by `expect_statement_end` in `stmt.rs` |
| A cut, `xs[3..]` | `crates/dz_check/src/check.rs`, `slice_range` |
| The tests | `tests/run/open_ranges`; `tests/workspace/typed` and `typeerrors`; `crates/dz_parse/tests/parse.rs`, `a_range_ends_at_the_line_end`; `crates/dz/tests/run.rs`, `an_open_range_panics_past_its_largest_value` |
