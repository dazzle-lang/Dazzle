---
id: T-0897
title: A function that gives its `&` parameter to a `parallel` block may be given a `#[thread_local]` static
milestone: M19
status: open
kind: bug
area: concurrency
filed: 2026-12-22
---

T-0800 refuses a reference into a `#[thread_local]` static where it is given to another thread, in the
function that names the static. Given to a function first, it is not seen (ThreadSanitizer reports the
race):

```dz
fn both(w: &Word) {
    parallel {
        flip()          // writes the static `WORD` by name, on this thread
        watch(w)        // reads it on another
    }
}

fn main() {
    both(&WORD)
}
```

Neither function is wrong alone: `both` may be given any `Word`, and `main` cannot see that `both`
has another thread read it. A parameter another thread *writes* is in the `lends` clause, and there
T-0800 does refuse the call. One it only reads is in no clause, by design (§22.12).

## Where the code is

| Piece | Location |
|---|---|
| Where a reference going to another thread is seen | `thread_local_lent` and its four callers, `crates/dz_flow/src/ties/body.rs` |
| A fact worked out from the bodies a function calls, and put in the cache key | `crates/dz_flow/src/rc_writes.rs` |

## The plan

Work out for each function which of its `&` parameters it gives to another thread: as an argument of a
call in `parallel`, read in a pass of a `parallel for`, or given on to a function that does. That is a
fact over the call graph, as `RcWrites` is, with nothing written in a signature, and `invoke` then asks
it of each argument beside `record_lends`. A call through a function value, a trait or a `virtual`
method asks it of every function it may be, as `call_writes` does.

