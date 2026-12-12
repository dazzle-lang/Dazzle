---
id: T-0576
title: A `List` index out of range panics at a line in std, not at the caller's
milestone: none
status: done
kind: bug
area: stdlib
---

An out-of-range `List` index panics with `at <std>/collections/list.dz:824:5`, not the
user's line. An out-of-range array index names the user's line. Invariant 5 says error
messages point at user code. The index operator could take a `loc: SourceLocation =
#location` as `push` does, or the panic could report its caller.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

Built as suggested (the user's call, r262). `Index::index` and `IndexMut::index_mut` take
`loc: SourceLocation = #location`, as `Slice::cut` does, and `b[i]` fills it from the line
that indexed; `List`'s and `Deque`'s out-of-line panics take it. An out-of-range index now
says `at src/main.dz:3:9`, which `a_viewed_list_is_still_bounds_checked` pins in both builds.
Every implementation of the two traits in the tests adds the parameter. A C++ class's
`operator[]` (`foreign_operators`) keeps its own one-parameter signature, and indexing one
still builds and runs (checked by hand: no test indexes an imported class).

| Where | |
|---|---|
| `crates/dz_project/src/std/core/ops.dz` | `Index`, `IndexMut` |
| `crates/dz_project/src/std/collections/list.dz`, `deque.dz` | `index`, `index_mut` and their panics |
| `crates/dz_check/src/check.rs`, `operator_call` | `b[i]`'s call, whose `loc` is the default |
| `docs/spec/11-operators.md`, §11.2 | the traits and the rule |

Measured with `tools/bench_ab.py --instructions` (Linux, clang, `--release`): no row moved; every program within 0.1% in instructions, and time, peak and faults within noise. Not measured on Windows.

The placement snapshot's program count moved from 180 to 181 with `tests/run/function_values_compared` (T-0612), whose commit did not run `dz_flow`'s tests.
