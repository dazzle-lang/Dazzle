---
id: T-0470
title: A closure's captures are not checked where it runs at the same time
milestone: M19
status: done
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

## What was done (2026-12-10)

Both checks now see a closure's captures (spec r236, §22.7):

- **`parallel` blocks (DZ0424, `dz_flow`).** The flow keeps each closure's captures as it
  walks it, each a `&` or `&mut` node with what it reaches, and `record_parallel` gives a call
  a closure argument as those captures, one by one, so a `&mut` one writes its place. A
  local bound once (not `mut`) to a closure is given as that closure. Any other value whose
  type is or holds a `view fn` (`Table::holds_view_fn`: a parameter, a view struct's field)
  is taken to write everything it views, since its type does not say what it writes. Findings
  point at the closure, not at the capture nodes the compiler made at its first byte.
- **`parallel for` (DZ0430, `dz_check`).** Where the checker builds a closure's captures, one
  that writes a place from outside the loop is reported, "written through a closure". A pass
  that uses a closure from outside the loop is reported when it writes what it captures, or
  may (a parameter, a value holding one); one bound once to a local that only reads is fine.
  A loop now records how many closures it is inside, so a local of a closure made in a pass is
  never taken for one from outside the loop (`outside`): `let mut k = 0; k += 1` in such a
  closure was refused before, DZ0430 on `k`, its number being low in the closure's body.

Tests: seven programs in `tests/errors/` (`parallel_closures_both_write`,
`parallel_closure_writes_beside_read`, `parallel_closure_from_local`,
`parallel_view_struct_holds_closure`, `parallel_for_closure_writes_outside`,
`parallel_for_outside_closure_writes`, `parallel_for_closure_parameter`), and
`typed_parallel_closures` in `tests/workspace/typed`: a closure reading a `Share` capture
from every pass, made there and bound once outside, two calls of a block each reading through
one, and one made in a pass writing that pass's own local, and its own.

Left as it is: a read-only closure handed on through a parameter, or kept in a view struct, is
refused where a writer would be. Telling would need the closure's type to say whether it writes.

## Where the code is

| What | Where |
|---|---|
| The rule between calls of a `parallel` block (DZ0424) | `crates/dz_flow/src/ties/body.rs`, `ParallelConflict` |
| What a `parallel for` body may use from outside (DZ0430, DZ0433) | `crates/dz_check/src/check/parallel_for.rs` |
| Closures and their captures | `crates/dz_check` (closure typing, r207), `DZ0438` in `crates/dz_flow/src/ties/body.rs` |
| A closure argument given as its captures, and a value holding a `view fn` as a writer | `crates/dz_flow/src/ties/body.rs`: `closure_envs`, `closure_locals`, `record_parallel` |
| A pass's closure writing, or using one from outside | `crates/dz_check/src/check.rs` (`closure`, the `let` arm: `closure_writes`, `closure_locals`), `crates/dz_check/src/check/parallel_for.rs` (`parallel_capture_written`, `outer_closure`, `outside`) |
| Whether a type holds a view closure | `crates/dz_check/src/threads.rs`, `Table::holds_view_fn` |
| Spec | §22.7, §22.3, §7.8 |
