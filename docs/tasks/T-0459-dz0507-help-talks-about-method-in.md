---
id: T-0459
title: DZ0507's help talks about a method in a free function
milestone: M12
status: done
kind: bug
area: checker
---

**Done 2026-12-07.** Reported from a session using Dazzle on a real project. Writing a field
through something read-only gave one help wherever it was:

```dz
fn reset(nodes: &List<Node>) {
    let n = nodes.get(0) or return
    n.next = 0      // DZ0507: "this method takes `&self`, so make it take `&mut self`"
}
```

`reset` has no `self`. The refusal is right; the help named a cause that is not there. The
same help came for a `let` value that is not `mut` (`let p = P{…}; p.x = 2`), where the fix is
`let mut p`.

`describe_place` now follows the place back to what makes it read-only:

- a `&T` reference: a parameter is told to take `&mut T`; anything else, to get a `&mut T`
  instead, as `get_mut` hands out where `get` hands out a `&`; a `&T` field of a view struct,
  to be declared `&mut T`;
- a value: whatever holds it, so a `let` gets `let mut`, a parameter `mut`, a binding its own
  help, and `self` or a field of it in a `&self` method the method help, which is now the
  only place that help appears.

Also from that report: a value whose type has a `drop` is used where it is dropped, since the
`drop` *may* read what it views (§6.7). DZ0413's label said it "reads" them, even for a `drop`
that reads nothing. It now says "may read".

## Where the code is

| What | Where |
|---|---|
| The help for a place that cannot be written | `crates/dz_check/src/check.rs`, `describe_place`, `read_only_ref_help`, `SELF_FIELD_HELP` |
| The test | `crates/dz_check/tests/check.rs`, `a_read_only_field_write_names_what_makes_it_read_only` |
| DZ0413's label for a drop | `crates/dz_flow/src/ties/report.rs`, the `u.by_drop` arm |
