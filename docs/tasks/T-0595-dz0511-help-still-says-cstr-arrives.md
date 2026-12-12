---
id: T-0595
title: DZ0511's help still says a `cstr` arrives with `String` (M12)
milestone: none
status: open
kind: bug
area: tooling
---

For a runtime `&str as &cstr`, `DZ0511`'s help says it "cannot become a `cstr` yet… arrives
with the stdlib's `String` (§19 M12)". `String` exists; the help should say what to do now.

| Where | |
|---|---|
| `crates/dz_check/` | the `DZ0511` help |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
