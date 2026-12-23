---
id: T-0969
title: Paths over about 260 characters fail on Windows
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B13: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). A path of any length opens on Windows. One past 247 characters, the most Windows
takes for a folder, is made whole and given after `\\?\`; a relative one counts the folder it is from. It
was given as it was, and Windows takes 259.

The folder a program is in is still Windows' to limit, and so is what another program is handed.

## Where the code is

| What | Where |
|---|---|
| a path in UTF-16 | `crates/dz_c/src/runtime.rs`, `dz_wpath`, over `dz_wide` |
| tests | `tests/run/files`, `long_paths` |
