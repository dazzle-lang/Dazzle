---
id: T-1322
title: A temporary with a drop is dropped after what it views died in its statement
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found by the audit of references and views (RV-20). Safe code, accepted, that read freed memory:

```dz
let n = Says{ text: t.as_str() }.len() + grow(&mut t)      // `Says` prints `text` in its `drop`
```

**Why.** A local's `drop` is taken to read what it views (T-0127). A temporary's was not: its end was only a kill of its own place. So
what a statement makes on the way was free to outlive what it views until the statement's end. It reads it now where the statement
ends, where a branch ends that made it, and on every way out before that: `return`, `break`, `or return` in a later argument.

## Where the code is

| What | Where |
|---|---|
| A temporary as its statement ends, and as a jump leaves it | `made_end`, `made_left`, `crates/dz_flow/src/ties/body/places.rs` |
| The jumps | `unwind`, `ties/body/stmts.rs` |
| Tests | `tests/errors/temporary_drop_reads_what_died.dz`, `tests/run/temporary_with_a_drop` |
