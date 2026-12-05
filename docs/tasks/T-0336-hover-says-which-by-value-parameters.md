---
id: T-0336
title: The hover says which by-value parameters stay in the call
milestone: M22
status: done
kind: feature
area: ownership
---

**Done (2026-12-05).** Hovering a function, at its declaration or at a call, or one of its
by-value parameters, where it is bound or used, adds a section after the signature with one
line per parameter that stays in the call, and nothing for one the function keeps or one that
owns no memory. The hover reads placement's own summary through `Staying::staying_locals`,
which maps it back to the body's parameters as `staying_params` does, from the editor's
`Analysis::placements`; with `[build] regions = false` it says nothing, as it says nothing
of an allocation. `hover_says_which_by_value_parameters_stay_in_the_call` in
`dz_lsp/tests/ide.rs` pins both cases on `tests/run/regions` plus a function that returns,
sends and drops one parameter each. VS Code shows the server's Markdown as it is: the
extension adds nothing to hover. `docs/log/m22-placement.md` has the rest.

The user's call of 2026-12-02, on [T-0142](T-0142-by-value-parameter-placement-inferred-only.md)'s
question: the inferred summary of which by-value parameters *stay in the call* (the function only
reads, borrows, copies or drops them, so what a caller passes keeps the caller's region) is shown
on hover, not written in the source. No language change.

**What it looks like.** Hovering a function, or a by-value parameter of one, adds a line such as

```text
`xs`: stays in the call; what a caller passes keeps the caller's region
```

and nothing for a parameter that is kept (`sends`, returned, stored), whose clause already says so.

**Where the code is**

| Piece | Where |
|---|---|
| The summary | `Staying::param_stays` in `crates/dz_flow/src/placement.rs`; `Staying::staying_locals` gives a body's staying parameters as its locals |
| Where placement is read for hover | `Analysis::placements` in `crates/dz_driver/src/lib.rs`, through `placed` in `crates/dz_lsp/src/ide.rs` (nothing with `[build] regions = false`) |
| The hover itself, and how it shows placement | `info_at` in `crates/dz_lsp/src/ide.rs`: `staying_note` (with `function_body`, `with_note`) for this, `with_memory` for an allocation's `region:`/`heap:` line |
| The hover's tests | `crates/dz_lsp/tests/ide.rs`: `hover_says_which_by_value_parameters_stay_in_the_call`, `hover_shows_where_each_allocation_goes` |

Done means: a hover on such a function and on the parameter says it, one that keeps its argument
says nothing, a test pins both, and the editor shows it (VS Code).
