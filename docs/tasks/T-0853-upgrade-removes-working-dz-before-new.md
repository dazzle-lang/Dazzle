---
id: T-0853
title: An upgrade removes the working `dz` before the new one is known to run
milestone: none
status: done
kind: bug
area: packaging
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-69](../audit-2026-12-22.md#aud-69): **medium**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23. Both installers unpack inside `DAZZLE_HOME` and run that `dz --version` first: one that
does not run changes nothing, and says what it said. Each file is then renamed into place and what the
release no longer has is deleted last. On Windows the old files are renamed away first, which works on a
`dz` that is running (VS Code's `dz lsp` stopped an upgrade half-way), and all go back when one cannot
be replaced. What they say a build needs was still from when `dz` wrote C++; it is now what the site's
install page says. `crates/dz/tests/install.rs`; the shell one was run on Ubuntu too.
