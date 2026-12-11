---
id: T-0545
title: "A parallel block's let inside a loop is refused as moved twice, naming result·"
milestone: M19
status: done
kind: bug
area: ownership
---

**Done on 2026-12-11.** The move pass (`dz_flow/src/lib.rs`, `StmtKind::Parallel`) now
revives every result local a block binds, after its calls, as a `let` revives its own: the
block writes each one again every time it runs. A message that would name a local the
checker made, one whose name ends in `·`, says "what this call returns" instead of the
name. `tests/flow/parallel_result_in_loop.dz` holds a block in a `for`, a `while`, and a
loop in a `parallel for`'s body, all accepted (six false DZ0401s before), beside a result
moved twice in one pass, still refused and named `r`. `tests/run/parallel_results` runs the
reported program's shape and prints each pass.

Found on 2026-12-10. A `parallel` block that binds a result, in a loop,
is refused on the second pass, and the message names the checker's hidden local:

```dz
fn make() -> String {
    return String("x")
}

fn idle() {}

fn main() {
    for _i in 0..3 {
        parallel {
            idle()
            let r = make()
        }
        println!("{}", r)
    }
}
```

```
error[DZ0401]: `result·` was moved and cannot be used again
  │             let r = make()
  │                     ^^^^^^ this runs more than once, and the second time it finds nothing here
```

The same block in a function called from the loop is accepted, so the program is valid.
Two faults:

- **The false refusal.** The checker binds each call's result to a hidden local, `result·`,
  and then moves it into `r`. The flow pass sees the move but not the block as writing the
  hidden local again on the next pass, so the second pass reads a moved-from local. The block
  should count as assigning every result local it binds, each time it runs.
- **The name.** `result·` is the compiler's, not the program's (invariant 5). Once the first
  is fixed this cannot be reached; if any message can still name a hidden local, name what the
  user wrote (`r`, or "what `make` returns").

Add the program to `tests/run/parallel_results/` (or a new run test) as accepted, printing
`x` three times, and a `tests/flow/` case with a `let` in a `while` and in a `parallel for`'s
body.

## Where the code is

| What | Where |
|---|---|
| The hidden result local, `result·`, and the `let` that reads it after the block | `crates/dz_check/src/check/parallel.rs` (~136, the `lets` loop after it) |
| Moves and re-initialisation in loops, DZ0401 | `crates/dz_flow/src/lib.rs`: `stmt`'s `StmtKind::Parallel` arm revives the results; `revive`, `check_live` (the message) |
| How the C backend writes the results | `parallel`, `crates/dz_c/src/lower.rs` (~6727) |
| The rule | spec §22.3, "A `let` binds what its call returns" |
