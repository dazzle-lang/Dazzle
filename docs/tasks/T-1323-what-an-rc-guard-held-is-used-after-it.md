---
id: T-1323
title: A view into an Rc's value outlives the block that held the value
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found by the audit of references and views (RV-18). Safe code, accepted, that read freed memory:

```dz
let mut v: &[]i32 = &[1]
if let &n = r { v = n.l[..] }        // the strong `Rc` the `if let` took ends here
r = null                             // the last one
println!("{}", v[0])
```

**Why.** `if let` and `or` take a strong `Rc` of their own, which is what keeps a view of the value valid; so writing over an `Rc` is no
kill, and needs no clause (§14.5). Nothing ended the views when that `Rc` did. What is got through one now carries it, as what a
view struct with a `drop` lent carries that (D-0226), and ends with its block.

**While the outer `Rc` is untouched** such a view is still good, and could be let live. How much code would use that was counted: of the
1183 programs of the repository, `tests/run`, the examples and the bench programs among them, none. It would also have to
be ended by every call that may write over that `Rc`, which no clause says. So the rule is the short one: the block.

## Where the code is

| What | Where |
|---|---|
| The guard given to what is got through it | `Guarded` in `crates/dz_flow/src/ties/body/exprs.rs` |
| Its end | `Exit::Guard`, `guard_ends` in `ties/body/handles.rs` |
| It is not a view struct that a parallel call may end | `lenders_read_in_parallel`, `ties/body/guards.rs` |
| The message | `got_from_an_rc`, and `view_escapes`, `crates/dz_flow/src/ties/report.rs` |
| Tests | `tests/errors/rc_value_after_its_block.dz`, `tests/run/rc_value_while_held` |
