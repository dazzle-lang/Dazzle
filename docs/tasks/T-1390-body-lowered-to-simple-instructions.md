---
id: T-1390
title: A body lowered to simple instructions, for the new reference checker
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
closed: 2026-12-27
---

The reference checker walks the typed tree, so each rule is written once for each construct, and a
construct a rule forgot is a hole no test names. The new one reads a graph of a few simple
instructions instead (borrow, read, write, call, make, end, use), in which everything a line does
not show is written out: temporaries, drops on every way out, the calls of a `for`, defaults,
copies, `defer`s, a guard's end. This is its first stage, the lowering. It decides nothing yet: no
diagnostic and no generated C depends on it.

`dz steps <file or folder> [--fn name]`, in no usage text, prints what a body becomes and what the
checks say of it.

## Where the code is

| What | Where |
|---|---|
| the data: names, paths, instructions, blocks | `crates/dz_flow/src/steps.rs` |
| the lowering's state, names, blocks, scopes | `steps/lower.rs`, `steps/scopes.rs` |
| values, places, conversions, literals, packs | `steps/values.rs`, `places.rs`, `coerce.rs`, `literals.rs`, `packs.rs` |
| calls and their defaults | `steps/calls.rs` |
| `if`, `switch`, `or`, `return`; loops; statements | `steps/control.rs`, `loops.rs`, `stmts.rs` |
| which ends happen, happen maybe, or not at all | `steps/settle.rs` |
| what must hold of every graph | `steps/check.rs` |
| the types a path goes through, and what drops | `steps/types.rs` |
| the text form | `steps/print.rs` |
| the tests | `crates/dz_flow/tests/steps.rs` |

## What a lowering is held to

`steps/check.rs` lists it at its top, and walks every way through every body of `std`, `tests/run`,
`tests/bench_programs`, `examples`, `tests/errors` and `tests/flow`. A rule there is never relaxed
for a body that breaks it.

Correct code has no `Unknown` step. Code with a mistake has one for an expression the checker
refused, a `break` or `continue` with no loop, a `for` over what nothing walks, and a `for` that
takes apart what is no tuple.

## What the next stage must know

- A drop is an `End`, or the `old` of a `Write`, never a call. The new value is there before the
  old one ends.
- `Element::Name` is one element only until that name ends: a loop's binding is another number on
  the next pass.
- A `handed` name is moved by a `return` while `defer`s are still to run, which may read it.
- A `for` over a local slice, or a field of one, reads that place on every pass, since the C does.
  Over anything else it reads a copy.
- An `Rc`'s guard is always a value that ends, where the C leaves out one it can prove idle.
- A pack's pattern is written out twice, with a way out before each: any number of parts.

## Found on the way, and not fixed here

- **A `while` whose condition takes a guard never drops it**: `while (h or return).n > 0 { h = null }`
  over an `&mut Rc<Noisy>` never runs the `Noisy`'s `drop`. The same in an `if` does. The steps end
  the guard with the condition.
- **A `for` over a local slice reads freed memory** when its body puts another slice in the local
  and frees that one's list: `for x in xs { xs = other.as_slice(); other = List<i32>() }` checks
  clean. `loops.rs` in `dz_c` keeps no copy of a subject that `is_simple`.
- **`make().len` of an array never calls `make`**, whose effects are lost.
