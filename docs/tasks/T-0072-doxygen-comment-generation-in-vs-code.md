---
id: T-0072
title: Doxygen comment generation in the VS Code extension
milestone: M9
status: done
kind: feature
area: editor
---

**Doxygen comment generation in the VS Code extension** — typing `///` above a
declaration expands to a stub with one `@param` per parameter and an `@return` when the
signature has one. Entirely extension-side: the client already runs `dz lsp`, and the
outline query already knows every declaration's parameters, so the information is there.
Self-contained, and the right size for a first contribution to `editors/vscode`.

## Done (2026-12-15)

The convention is D-0171, the user's preference: a doc comment documents a parameter with
`@param name …` and a result with `@return …` (spec §2.3, r281). Built in the language
server rather than the extension, as the extension's `CLAUDE.md` asks of anything that
needs the program read, so every editor gets it:

- **The stub.** `/` is a completion trigger. When the cursor is just after a `///` that is
  the only doc comment of a function, method or constructor, completion answers with one
  item that replaces the `///` with a summary line, an `@param` per parameter and an
  `@return` when there is a result, as a snippet whose tab stops walk the lines (plain text
  to an editor that takes no snippets). A parameter defaulted to `#location` is left out,
  and so is the receiver. Any other `/`, a division's, gets no answer, so typing one never
  opens a list of names.
- **Signature help** gives each parameter its `@param` as its documentation, which the
  editor shows while that argument is typed, for Dazzle functions and imported C ones alike.
- **Hover** already laid Doxygen out, written for C headers (`doxygen`); its parsing is now
  `doc_parts`, shared with signature help.

`std` is still prose; rewriting its comments is T-0658. Not tried in VS Code itself, which
this machine does not have; the server's answer is tested through the protocol.

| What | Where |
|---|---|
| The stub | `crates/dz_lsp/src/ide.rs`: `doc_stub`, `DocStub`, `snippet_as_text` |
| Offered on `/` | `crates/dz_lsp/src/lib.rs`: `complete`, `doc_stub_item`, `takes_snippets` |
| Each parameter's `@param` | `crates/dz_lsp/src/ide.rs`: `Signature::new`, `doxygen_params`, `doc_parts` |
| Tests | `crates/dz_lsp/tests/ide.rs`: `typing_three_slashes_above_a_function_offers_its_doc_comment`, `three_slashes_offer_nothing_where_there_is_nothing_to_stub`, `signature_help_gives_each_parameter_its_param_line`; `crates/dz_lsp/src/lib.rs`: `a_slash_asks_for_the_doc_stub_and_nothing_else` |

