---
id: T-0861
title: The VS Code extension's copy of `dz` loses the bundled libclang
milestone: M9
status: open
kind: bug
area: editor
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-84](../audit-2026-12-22.md#aud-84): **medium**, reproduced once. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `editors/vscode/extension.js`, about line 55
- `crates/dz_cppimport/src/clang.rs`, about line 416
