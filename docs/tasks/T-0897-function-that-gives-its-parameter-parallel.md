---
id: T-0897
title: A function that gives its `&` parameter to a `parallel` block may be given a `#[thread_local]` static
milestone: M19
status: done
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
| Which parameters each function gives to another thread, over the call graph | `crates/dz_flow/src/thread_reads.rs`; in `RcWrites`, and so in the cache key |
| What a body gives of its parameters to threads and calls | `given_to_threads`, `gives_to_threads`, `crates/dz_flow/src/ties/body.rs` |
| Where a reference going to another thread is seen | `thread_local_lent`, same file |

## Done (2026-12-23, r346)

As planned: a fact over the call graph, with nothing in a signature. Each body is walked once, saying
which of its parameters it gives to a thread and which to each call or closure; a fixpoint over those
gives every function's, and a call is asked it of each argument. The error shows the other end too, "given
to another thread here". A call through a function value, a trait object or a type parameter is any
function it may be. Only a program with a `#[thread_local]` static of its own and something `parallel`
is walked, so nothing else pays for it.

Left out: a `drop` or a `clone` written by hand, on a view struct holding such a reference, that runs a
`parallel` block. No line calls either with the reference as an argument.

Found with it, and fixed here: T-0929.
