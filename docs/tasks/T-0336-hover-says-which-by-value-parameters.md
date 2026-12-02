---
id: T-0336
title: The hover says which by-value parameters stay in the call
milestone: M22
status: open
kind: feature
area: ownership
---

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
| The summary | `Staying::param_stays` in `crates/dz_flow/src/placement.rs` |
| Where placement is read for hover | `Analysis::placements` in `crates/dz_driver/src/lib.rs` |
| The hover itself, and how it shows placement today | `hover` in `crates/dz_lsp/src/ide.rs` (the `region:`/`heap:` line for an allocation) |
| The hover's tests | `crates/dz_lsp` tests: `hover_shows_where_each_allocation_goes` |

Done means: a hover on such a function and on the parameter says it, one that keeps its argument
says nothing, a test pins both, and the editor shows it (VS Code).
