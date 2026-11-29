---
id: T-0303
title: DZ0516 on an optional's or return in a !-> function says the function returns T
milestone: M20
status: done
done: 2026-11-29
kind: bug
area: checker
---

Found 2026-11-29, writing a first program in a review of the project.

**What it is.** An absence does not become a failure: `or return` on a `T?` inside a `!->`
function is refused, as §9.5's table says. The refusal is right and its help is wrong.

```dz
fn parse(line: &str) !-> i32 {
    let qty = line.parse_i64() or return      // DZ0516
    return qty as i32
}
```

```text
error[DZ0516]: the failure has nowhere to go
  = help: this function returns `i32`, so a bare `return` has no value to give — supply a
    fallback instead (spec §9.5)
```

The function returns `!-> i32`, not `i32`, and its author wrote `or return` because it can
carry a failure. What they need to hear is that `none` is not an `Error`, and what to write:

```dz
    let qty = line.parse_i64() or return error("not a number: {}", line)
```

**Why it matters.** Parsing text inside a function that can fail is the first thing a
program that reads a file does, and anyone from Rust expects `?` to do this. The message as
it is reads as if the compiler had not seen the `!`.

**Why it is this way.** The help has two branches, by what is on the left of `or`: a
fallible call, or anything else. The second prints the function's result type and does not
ask whether the function is fallible.

**What it would take.** Compiler work only. A third branch: the left is an optional or a
pointer and the function is `!->`, with a help that says an absence carries no error and
offers `or return error("…")`. A `tests/errors` file for it. It also belongs in the list
[T-0059](T-0059-diagnostics-for-habits-from-rust-c.md) keeps, as Rust's `?` on an `Option`
in a function returning `Result`.

## Where the code is

| Piece | Location |
|---|---|
| The help's two branches | `TRY_OUTSIDE_FALLIBLE` under `!carries` in `crates/dz_check/src/check.rs` (~10857) |
| The rule | §9.5's table; `dz explain DZ0516` |

**Done 2026-11-29.** An optional or a pointer on the left of `or return` in a `!->` function has a message of its own: "an absence is not a failure to pass on", with a help that says the function returns an `Error`, an absence carries none, and offers `… or return error("…")`. `tests/errors/absence_does_not_propagate_as_failure.dz`.
