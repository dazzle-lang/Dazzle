---
id: T-1506
title: Bodies are type-checked one after another, on one thread
milestone: M12
status: open
kind: feature
area: checker
filed: 2026-12-28
---

With ownership, placement and instantiation shared out (T-1458, T-1501) and the C made faster (T-1505), type checking is half of what the main thread does alone in analysis: 140 of the 1,057 ms of an edit's build of
`examples/roguelike`, and of each keystroke in the editor what the changed layer costs. Four fifths of it is bodies, each checked against signatures that are all known by then.

What is in the way: a body is checked through `&mut Ctx`, and may change it. What it changes has to be listed first (the numbers given to type parameters, constants folded when first asked for, what a declaration inside a body adds, the
optionals written, the diagnostics), and each made the body's own and put together in the order of the bodies, or settled before the first body. The numbers are the hard part: they are in the types, and so in the snapshots and the store.

Done when a check of `examples/roguelike` has the same diagnostics and the same typed tree, and the phase takes less than half of what it does.

## Where the code is

| What | Where |
|---|---|
| the four passes, bodies the last | `check_layer` in `crates/dz_check/src/lib.rs` |
| what a body changes | `Ctx` in the same file; `crates/dz_check/src/check/decls.rs`: `function_body` |
| the threads | `on_each` in `crates/dz_flow/src/share.rs`, which would have to move to a crate below |
