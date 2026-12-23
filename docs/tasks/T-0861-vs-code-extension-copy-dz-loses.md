---
id: T-0861
title: The VS Code extension's copy of `dz` loses the bundled libclang
milestone: M9
status: done
kind: bug
area: editor
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-84](../audit-2026-12-22.md#aud-84): **medium**, reproduced once. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `editors/vscode/extension.js`, about line 55
- `crates/dz_cppimport/src/clang.rs`, about line 416

Done 2026-12-23. `stage` in `editors/vscode/extension.js` copies only what `cargo build` made, which it tells by the
`dz.d` cargo writes beside it. An installed `dz` runs where it is, with the libclang beside it. It need not be
copied: `dz upgrade` replaces one that is running (T-0853). Checked with `node --check`; there is no test of the
extension.
