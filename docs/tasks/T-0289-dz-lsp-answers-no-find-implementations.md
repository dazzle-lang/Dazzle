---
id: T-0289
title: dz lsp answers no find-implementations or call hierarchy
milestone: M9
status: open
kind: deferral
area: editor
where: `crates/dz_lsp/src/lib.rs`, the capabilities and `publish`
---

**What it is.** Claude Code's `LSP` tool (T-0288) also offers *find implementations* and a
*call hierarchy*. `dz lsp` announces neither, so asking for which types implement a trait,
or who calls who, gets no answer there. `dz query references` lists every use with the
function it is in, which covers callers one level deep.

**Also seen there:** the server publishes an empty set of diagnostics for each file of `std`'s
editor copy, a dozen and more notifications a client must discard.
