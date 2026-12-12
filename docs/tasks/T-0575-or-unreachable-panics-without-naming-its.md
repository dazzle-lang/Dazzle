---
id: T-0575
title: `or unreachable` panics without naming its line
milestone: none
status: done
kind: bug
area: runtime
---

Spec §9.4 says `x or unreachable` panics naming the line. It prints only
`panic: reached code marked unreachable`, in debug and release builds: the runtime's
`dz_unreachable()` takes no location.

## What was done (2026-12-12)

The lowering's comment said every build panics with the location, and the call it made took
none. `or unreachable` now calls the runtime's `dz_panic_unreachable` with the location of
the operand, what failed, as `panic` and a bounds check name theirs:
`at src/main.dz:5:13`, in a debug build and an optimised one. Inside `unsafe` an optimised
build still tells the C compiler the path is never taken (§9.4). `dz_unreachable`, with no
location, stays for the paths the compiler itself knows cannot be taken, such as the end of a
`switch` that covers every case.

`tests/run/unreachable_names_line` fails one and expects the line, under every compiler and
build the run corpus is held to.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | `or_failure`'s `OrClause::Unreachable`; its three callers pass the operand's span |
| `crates/dz_c/src/runtime.rs` | `dz_panic_unreachable`, beside `dz_unreachable` |
| `tests/run/unreachable_names_line/` | the program |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
