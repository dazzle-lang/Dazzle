---
id: T-0976
title: `Path("..")` has a stem of `.` and takes an extension
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B19: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). The dots a name starts with begin no extension: `..` and `...` have none, and are
their own stem, as `.gitignore` was already. `with_extension` leaves a path that ends in no name, `..`,
`.` or a root, as it is.

## Where the code is

| What | Where |
|---|---|
| the last dot, and `with_extension` | `crates/dz_project/src/std/io/path.dz` |
| tests | `tests/run/files`, `paths` |
