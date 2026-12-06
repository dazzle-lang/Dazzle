---
id: T-0267
title: A parallel block hands back its calls' results
milestone: M19
status: done
kind: feature
area: concurrency
---

**What is missing.** Each call in `parallel { … }` returns nothing (DZ0597), the user's choice
for its first step (D-0118); a result is written through a `&mut` argument. Rust's
`rayon::join` returns a tuple, and so could the block: `let (a, b) = parallel { f() g() }`.

**What it needs.** A language decision first: the spelling, and whether a block with results
is an expression. Then a result that owns memory is built on the heap, or where the caller
wants it, never in a worker's region (§22.6), and a fallible call's failure has somewhere to
go.

## Proposed (2026-11-28), for the user to decide

**A `let` in the block.** A line of `parallel { … }` may be `let name = call(…)`, and `name`
is a local of the enclosing block from the line after `parallel { … }` on:

```dz
parallel {
    let mesh = build_mesh(&chunk)
    let path = find_path(&grid, start, goal)
    log_frame(&stats)                 // a call that returns nothing stays as it is
}
draw(&mesh, &path)
```

Why this over Rust's tuple, `let (mesh, path) = parallel { build_mesh(…) find_path(…) }`:

- each result is named where its call is, so a block of five calls does not depend on
  counting positions, and a call that returns nothing needs no `()` in the tuple;
- §22.3 already says the block "opens no scope of its own, since it declares nothing": with
  this, it declares into the scope it is in, so the sentence becomes "declares only its
  `let`s, into the block around it", and the block stays a statement, not an expression;
- it is what Swift's `async let` does, and it reads like the code before it was parallel.

**The rules that come with it.**

1. **No call uses another's result.** `let a = f()` beside `g(&a)` in the same block is an
   error (a new code): every call starts before any has finished. The name exists only after
   the block.
2. **A result crosses back to the block's thread**, after its call has finished and before
   anything reads it, so its type is `Send` (§22.2), as a value moved into a call is. A view a
   call returns, `-> &T in a`, is tied as the signature says, as after a plain call, since the
   block ends only once the call has.
3. **Where it is built.** A result that owns memory is made on a worker, whose region is its
   own (§22.6), so it goes on the heap, as what a pass makes does. A plain value is built in
   the caller's frame: the generated C is one uninitialised slot per `let` in the block's function,
   which the worker's call fills.
4. **A fallible call** (`!->`) needs its `or` there, since a failure is not a value (§9):
   `let mesh = build_mesh(&chunk) or Mesh::empty()` runs the fallback on the worker. **`or
   return`** is the question to decide: it cannot jump out of a worker, but it can be
   propagated after the block ends: every call finishes, the results of the others are
   dropped, and the first failure in written order is returned. Deterministic, and what
   `?` on `rayon::join`'s pair gives. Refusing `or return` in the block is the smaller first
   step; I would allow it, with that order.
5. A `let` with a pattern, `let (a, b) = f()`, works as it does outside the block.

**What it changes.** §22.3's first bullet ("Each line is one call … that returns nothing"),
DZ0597, D-0118's "results are not handed back yet", and §20's grammar for the block. A §21
row. Codegen: `Emitter::parallel` gives each `let` a slot and each worker's job a pointer to
it; the ties walk binds the local after the block from the call's result, as `let` does now.

**The other way, if positions are preferred**: the block as an expression whose value is the
tuple of its calls' results, unit calls left out. Rules 1 to 4 are the same.

## Built (2026-12-06, r211)

The user chose the `let` over the tuple (D-0153): positions let a call added later, or a
`bool` read from the wrong place, go unnoticed. `or return` is allowed, first failure in
written order. One change from the proposal: an `or` clause runs after the block on the
block's thread, not on the worker, so a fallback needs nothing of §22.2 and the clauses run in
written order, which is what picks `or return`'s failure.

How it is built: the checker gives each `let` line's call a hidden local, `result·`, which
the block's statement declares (`StmtKind::Parallel`'s `results`), and places an ordinary
`let` after the block that reads it, with the line's pattern and `or` clause. So ownership,
moves, placement and ties see a `let` as anywhere; only the ties walk binds the hidden local
to its call's value, so a returned view is tied. The C job writes its call's result through a
pointer into that local, a fallible one through the body's by-value wrapper, whole. The
local's drop is in scope until its `let` moves it out, so an `or return` drops what later
lines made. A `T!` got drop glue for this.

ThreadSanitizer found the runtime's ring of four error messages shared between threads
(`g_error_text`), which a `parallel for` making errors in its passes could already race on;
it is each thread's own now. T-0435 records a bug met on the way: a struct's own `drop` that
prints is skipped for a value in a region.

## Where the code is

| Piece | Location |
|---|---|
| Names bound after the block, DZ0324 | `crates/dz_resolve/src/walk.rs`: `parallel`, `parallel_result_named` |
| The lines, the hidden locals and the `let`s after | `crates/dz_check/src/check/parallel.rs`: `parallel_stmt`; `or_on` and `parallel_after` in `check.rs` |
| The node | `StmtKind::Parallel { calls, results }` in `crates/dz_hir/src/lib.rs` |
| Ties of a result | `crates/dz_flow/src/ties/body.rs`, the `Parallel` arm |
| The emitted block | `crates/dz_c/src/lower.rs`: `parallel`, `parallel_result_taken`; `Ty::Fallible` in `make_drop_glue` (`glue.rs`); the runtime's `dz_native_parallel_run` in `crates/dz_c/src/runtime.rs` |
| Tests | `tests/run/parallel_results`, `tests/errors/parallel_result_*.dz`, `parallel_results` in `tests/workspace/typed`, `parallel_result_mistakes` in `typeerrors` |
