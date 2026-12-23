---
id: T-0953
title: What `if let` binds by value in a loop cannot be moved
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A11 and B3: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

## Where the code is

| What | Where |
|---|---|
| what an `if let` or a `switch` arm binds | `crates/dz_flow/src/lib.rs`, `read`, its `IfLet` and `Switch` arms, and `revive` |
| what is moved after the branches | the same file, `branches` |
| the hidden name of a pattern's whole | `dz_ast::IF_LET_WHOLE`, read in `check_live` |

**Done** (2026-12-23): the binding is bound anew each time the `if let` runs, as a `let` is, so a
loop's next pass finds it there. The tuple form is a hidden local taken apart, so it is the same
line. No message can print that local's name any more. A `switch` arm's binding is too.

Found beside it: a value moved before an `if` and given a new one in every branch was still
moved after it, since "nothing is moved" was read as "no branch goes on".
