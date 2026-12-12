---
id: T-0609
title: Run-level combination tests: every construct against every shape it meets, built and run
milestone: none
status: done
kind: feature
area: testing
---

The two worst findings of 2026-12-12 each live in one combination that no test had:

- T-0568: `or return` was tested in functions returning nothing or `!->`, never in one
  returning an optional.
- T-0569: a derived struct's drop was tested when it had fields to drop, never when it had
  nothing of its own.

Tests are written by whoever builds a feature, for the cases they think of, so a construct is
tested in the shapes it was built for and not in the others. The feature matrix
(`crates/dz_driver/tests/feature_matrix/`) crosses every statement-level construct with every
context it is written in, and `crates/dz/tests/matrix.rs` builds and runs that, but each cell
there leaves an `i32`: what a construct does depends on the type around it is out of its reach.

The work: a run-level matrix, generated rather than written by hand, that crosses a construct
with the shapes it meets, builds each program with each C compiler (warnings as errors, T-0607),
runs it, and compares its output with what the construct should do. A first set of axes:

- every way out of a function (`return`, `or return`, `!` propagation, falling off the end,
  `or unreachable`) × every result type (nothing, a value, `T?`, `(&T)?`, `!-> T`, a struct, a
  `String`);
- every drop shape (own `drop`, fields that need one, neither) × every inheritance shape (no
  base, a base with a drop, a chain of bases);
- every place a value lives (local, field, list element, region, heap) × every way it leaves
  (move, `take`, `replace`, return, `sends`).

Each cell is a short program whose expected output follows from the spec's rule, so a cell that
fails names the rule and the shape.

Proposed on 2026-12-12, with T-0607 and T-0608.

## What was built (2026-12-12)

`crates/dz/tests/shapes.rs`, three generated programs, one per axis. Each is built and run five
ways: for debugging with clang and with gcc (each warning-free), optimised, with
`--track-memory` (no leak), and with regions off (`DZ_REGIONS=0`). Its expected lines are
worked out in Rust beside the generator, from the rule the spec states, and a wrong line is
reported with the lines around it and both outputs written beside the program.
`DZ_SHAPES_KEEP=1` keeps every program, to read a cell.

- **`exits`**, 394 lines: eight ways out (`return` under an `if`, in a loop and in a `switch`
  arm; bare `or return`, which is §9.5's propagation; `or return value`; `or { return value }`;
  falling off the end; `or unreachable`) × nine result types (nothing, `i32`, `i32?`,
  `(&i32)?`, `!-> i32`, a struct holding a `String`, a `String`, the struct as an optional,
  `!-> String`), each where it can be written, on the path that leaves and the one that goes
  on. Every way out runs the function's `defer` and then its local's `drop`.
- **`drops`**, 1010 lines: four drop shapes (nothing, a `drop`, fields that have one, both) ×
  five inheritance shapes (none, a base with a `drop`, a base with a field that has one, a
  chain whose top has a `drop` and middle nothing, a chain with a `drop` at both levels and a
  field), each value dying seven ways (its scope ending, moved into a call, assigned over, in a
  `List`, in a struct, through a function returning its parameter, `take`n). Each `drop`
  prints a field that `make` sets and a reset leaves at its default, so a moved-from value's
  drop, which runs (D-0143), is seen and counted.
- **`places`**: five places (a local, a field, a `List` element, a `Box`, a local of an inner
  block, in that block's region) × five ways out (a move, `take`, `replace`, a return, a
  `push` into a list declared outside). Moving out of an element or through the `&mut` a
  `Box` lends is DZ0402, held by the checking corpora, so those cells are left out. The value
  owns a heap-sized `String`, which must arrive intact, the place must hold its defaults or
  the replacement, and each value made must die once.

**What it found.** A struct whose only `drop` was a base's, `struct Sub : Plain` with nothing
of its own, was moved as plain data: `dz_c` leaves out a moved-from local's drop where the drop
runs only `std`'s code (`drop_is_std_only`, T-0341), and that asked only whether the type
itself had a `drop`, so a moved-from `Sub` never ran `Plain`'s on its defaults, against §6.4's
D-0143. `tests/run/base_drop`, written for T-0569 that morning, had pinned the wrong output. It
asks of every type in the chain now. The other axes found nothing: T-0568's and T-0569's own
fixes hold in every shape.

## Where the code is

| Where | |
|---|---|
| `crates/dz/tests/shapes.rs` | the three axes, their expected output, and the harness that builds and runs each five ways |
| `crates/dz_driver/tests/feature_matrix/` and `crates/dz/tests/matrix.rs` | the statement-level matrix, checked and run, whose cells each leave an `i32` |
| `crates/dz_c/src/glue.rs`, `drop_is_std_only` | which moved-from drops `crates/dz_c/src/moved.rs` may leave out |
| `tests/run/` and its runner in `crates/dz/tests/run.rs` | hand-written programs, built, run and compared |
