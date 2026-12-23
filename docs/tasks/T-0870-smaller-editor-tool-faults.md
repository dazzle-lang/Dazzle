---
id: T-0870
title: Smaller editor and tool faults
milestone: M9
status: done
kind: bug
area: lsp
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-87](../audit-2026-12-22.md#aud-87): **low**, helper ran unless marked. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Done (2026-12-23)

- **Fixes that trade one error for another** are not offered: a `kills` on `Drop::drop`, or on an `impl` whose
  trait's method does not allow it (a note says so instead), and an empty arm in a `switch` whose value is used.
- **The server** reads its own messages (`crates/dz_lsp/src/stdio.rs`), so a malformed one is skipped, and answered
  where it asks something; it lets a project go once no open buffer is in it, with its diagnostics; a byte order
  mark is not counted as a column; and a call of a local function value shows that value's type.
- **gdb**: nothing to do. T-0790's naming of modules (`m_0nopt_Flag`) had already made the two names differ, tried in
  gdb with a module named `opt`.
- **The extension**: `dazzle` tasks run from a `tasks.json` and are listed by "Run Task"; `stopAtEntry` reaches
  CodeLLDB; a copy of the server is deleted once the window that made it is gone; C and C++ headers are watched. It
  was checked by `node --check` alone, not run in VS Code.
- **Colours**: `////` is a plain comment, `0XFF` a number, and every reserved word is marked.
- **The command line**: `dz run path -- args`, `dz fmt <folder>`, `dz explain A B`; a second project and an
  argument too many are refused; an error ends with one line naming `dz --help`, not the usage.
