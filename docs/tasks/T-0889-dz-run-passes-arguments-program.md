---
id: T-0889
title: `dz run` passes arguments to the program
milestone: M4
status: done
kind: feature
area: tooling
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 6.

**Arguments for the program under `dz run`**: `dz run . -- level2`.

**Done with T-0870**: what follows `--` is given to the program, of a project and of one file, and the spec says so (§17.3).
