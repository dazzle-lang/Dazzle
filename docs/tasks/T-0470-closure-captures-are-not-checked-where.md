---
id: T-0470
title: A closure's captures are not checked where it runs at the same time
milestone: M19
status: open
kind: bug
area: concurrency
---

A data race in safe code, which the checker accepts. Spec §22.7 says a closure passed to
code that runs at once has its captures checked as that code's arguments are (§22.3): a
captured `&mut` crosses into one call only, and a captured `&` only if it is `Share`. That is
not enforced:

```dz
fn run(f: view fn()) {
    f()
}

fn main() {
    let mut n = 0
    parallel {
        run(fn() { n += 1 })    // both calls write `n`: should be DZ0424
        run(fn() { n += 2 })
    }
    parallel for i in 0..100000 {
        run(fn() { n += 1 })    // every pass writes `n`: should be DZ0430
    }
    println!("{}", n)
}
```

`dz check` says nothing, and `dz run` printed `29301` where `100003` was meant: the passes'
writes to `n` raced. Found on 2026-12-07 while checking the threads wording against what is
built (T-0468's follow-up).

**What a fix has to do.** Where a closure is an argument of a call in a `parallel` block, or
is made inside a `parallel for` body, each capture is an argument of its own: a `&mut`
capture is a write of the captured place, a `&` capture a read, held to `Send`/`Share`
(DZ0599), to the rule between calls (DZ0424), and in a loop to DZ0430/DZ0433 like any other
use of a place from outside the loop. A closure passed through a function value or stored in
a view struct that crosses carries its captures the same way. Add each shape to
`tests/errors/` with its code, and a `typed/`-side case of a closure that only reads a
`Share` capture from every pass, which must stay accepted.

## Where the code is

| What | Where |
|---|---|
| The rule between calls of a `parallel` block (DZ0424) | `crates/dz_flow/src/ties/body.rs`, `ParallelConflict` |
| What a `parallel for` body may use from outside (DZ0430, DZ0433) | `crates/dz_check/src/check/parallel_for.rs` |
| Closures and their captures | `crates/dz_check` (closure typing, r207), `DZ0438` in `crates/dz_flow/src/ties/body.rs` |
| Spec | §22.7, §22.3, §7.8 |
