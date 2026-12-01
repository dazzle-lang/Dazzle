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

**Also seen there, and fixed (2026-12-01):** the server published an empty set of
diagnostics for every file of the project, each of `std`'s editor copies among them, after
every analysis: a dozen and more notifications a client had to discard on each keystroke.
`Server::analyse` now sends a file's diagnostics only when it has some or has just lost them
(`Project::published` holds the files whose last list was not empty);
`only_changed_diagnostics_are_published`, in `dz_lsp/src/lib.rs`, drives the server over an
in-memory connection to check it.
