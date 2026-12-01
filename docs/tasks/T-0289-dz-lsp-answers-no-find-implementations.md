---
id: T-0289
title: dz lsp answers no find-implementations or call hierarchy
milestone: M9
status: done
kind: deferral
area: editor
where: `crates/dz_lsp/src/ide.rs`, `implementations`, `call_item_at`, `incoming_calls`, `outgoing_calls`
---

**What it was.** Claude Code's `LSP` tool (T-0288) also offers *find implementations* and a
*call hierarchy*. `dz lsp` announced neither, so asking for which types implement a trait,
or who calls who, got no answer there. `dz query references` lists every use with the
function it is in, which covered callers one level deep.

**Done (2026-12-01).** Both are answered from the checked tree, where every call already
says what it calls, rather than from names:

- **Implementations** (`textDocument/implementation`, "Go to Implementations" in VS Code):
  on a trait, its `impl`s; on a trait's function, each implementation of it, asked at its
  declaration or at a call through the trait; on a struct, every struct that inherits it,
  however far down; on a `virtual` method, its overrides.
- **Call hierarchy** (`callHierarchy/prepare`, `incomingCalls`, `outgoingCalls`): from a
  function, method or constructor, declared or called. Incoming is every body with a call
  to it, with each call's place; an implementation's method is called through its trait,
  so its callers are the trait function's. Outgoing is what its body calls, each at its
  own declaration: a trait's function at the trait's, not at one of the implementations a
  call may reach.

The VS Code extension needed no change: `vscode-languageclient` turns both on when the
server announces them.

**Also seen there, and fixed (2026-12-01):** the server published an empty set of
diagnostics for every file of the project, each of `std`'s editor copies among them, after
every analysis: a dozen and more notifications a client had to discard on each keystroke.
`Server::analyse` now sends a file's diagnostics only when it has some or has just lost them
(`Project::published` holds the files whose last list was not empty);
`only_changed_diagnostics_are_published`, in `dz_lsp/src/lib.rs`, drives the server over an
in-memory connection to check it.

**Where the code is**

| Piece | Where |
|---|---|
| What a call reaches and what a body declares, matched: `Callable`, `callable_of`, `callable_called` | `dz_lsp/src/ide.rs` |
| Implementations: `implementations` (impls by trait, derived structs by base chain, implementing and overriding bodies) | `dz_lsp/src/ide.rs` |
| Call hierarchy: `CallItem`, `CallKind`, `call_item`, `function_at`, `call_item_at`, `incoming_calls`, `outgoing_calls` | `dz_lsp/src/ide.rs` |
| The protocol: `implementation_provider`, `call_hierarchy_provider`; `implementation`, `prepare_call_hierarchy`, `incoming_calls`, `outgoing_calls`, `item_at` | `dz_lsp/src/lib.rs` |
| Tests: `implementations_of_a_trait_and_of_its_functions`, `implementations_of_a_base_and_of_its_virtual_methods`, `call_hierarchy_in_and_out` | `dz_lsp/tests/ide.rs` |
