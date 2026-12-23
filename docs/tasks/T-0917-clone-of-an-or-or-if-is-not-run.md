---
id: T-0917
title: '`.clone()` of an `or`, an `if` or a `switch` does not call the `clone`'
milestone: M5
status: open
kind: bug
area: codegen
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0808. `(give() or make()).clone()` takes the value the `or` made and hands it on: a `clone` the program wrote is not run, so one that counts, registers or gives a new id does not. `make().clone()` runs it.

No memory is at risk: what the `or` or the `if` hands on is moved out of where it was, and using that again is `DZ0401`. The value is right where `clone` only copies.

## Where the code is

`expr_here` in `crates/dz_c/src/lower.rs` asks `is_clone`, but a control flow value is written straight into where it goes by `value_into`, which does not ask (`args_as_listed`, `value_into`'s callers).
