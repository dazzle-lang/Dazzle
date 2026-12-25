---
id: T-1162
title: A closure given to another thread is held to what it captures and does
milestone: M19
status: done
kind: bug
area: threads
filed: 2026-12-24
---

A `view fn`'s type says neither what the closure captured nor whether it touches a plain static, and nothing asked it of a closure
that parallel code calls or is given: `go(fn() { COUNT += 1 })`, where `go` lends its parameter to a `parallel` block, lost
counts, as did a closure in a struct, one called by a pass, and one that captured a `Receiver` or a raw pointer. §22.7 says
that what it captured is checked as arguments are. Found while looking at the threads audit's CT-06.

## Where the code is

| What | Where |
|---|---|
| each closure that reaches another thread, and the two rules | `crates/dz_flow/src/given.rs` |
| why a closure needs the main thread | `Body::main_thread_need`, set in `crates/dz_check/src/check/closures.rs` |
| what a lent holder of a closure writes (`DZ0424`) | `crates/dz_flow/src/ties/body/parallel.rs` |
| a `view fn` is not `Send` or `Share` on its own | `crosses` in `crates/dz_check/src/threads.rs` |

**Done** (2026-12-25). In each body, what goes to another thread and may hold a closure is followed back to every closure it may be:
through locals, fields, tuples, optionals, a `for`'s elements, other closures and what `std`'s functions are given. Each may
capture to read only what is `Share`, and to write only what is `Send` (`DZ0599`), and must need nothing of the main thread
(`DZ0598`, at the static or the call). It is by classes, not by flow, so a local that held such a closure once is held to it.

- A function that gives its own closure on says `lends`, so its caller is asked. One taken inside a `&` cannot be lent, since
  `lends` names nothing a function only reads (§22.12): giving it to a thread is refused, where it is taken by value it is not.
- **A closure that another function of the program returned, or stored in what it was lent, is refused**: only its body says what
  it captured. It is the most conservative choice. A clause on the function could allow it later.
- Two calls lent one struct by `&` whose closure writes are refused side by side, `DZ0424`: what a holder of a closure views counts
  as written, by `&` too.
- A `view fn` is neither `Send` nor `Share` as a type, so a `T: Send` bound takes none.

**Not checked**: what a program's own `ParallelIterate` holds, since its `part` is `unsafe` and vouches for it.

Tried: a closure written in the call, in a local, in a field, assigned later, in an array, a tuple, an optional, an `if`; one
that calls another; one that makes a `#[main_thread]` value; one that captures a guard, a `Receiver`, a raw pointer; through two
functions that lend; through a trait's method, a function value whose type lends, a method of the struct that holds it; one
returned, one stored by a callee; two calls that share one; a pass that makes its own.

Tests: `tests/errors/closure_given_to_a_thread`, `tests/run/closures_given_to_threads`.
