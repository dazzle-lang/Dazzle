---
id: T-0587
title: Stable vtable ids, which §7.6 and §17.6 describe, are not built
milestone: M13
status: done
kind: feature
area: codegen
---

Spec §7.6 and §17.6 say each trait table has a stable id. Nothing in the C backend gives a
table an id. Hot reload (§17.6) is what needs it.

| Where | |
|---|---|
| `crates/dz_c/src/dyns.rs`, `poly.rs` | where trait tables are written |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

**Moved to M13 (2026-12-13, the user):** hot reload is what needs it, so it is built with
hot reload. §7.6 and §17.6 say it is not built yet.

§7.6 and §17.6 say it is not built yet (2026-12-13); the task stays open for M13.

Built with `dz dev` (T-1580, 2026-12-30): a table is found again by its C name, which is of the type and the trait, and a type's number is its name's in such a build.
