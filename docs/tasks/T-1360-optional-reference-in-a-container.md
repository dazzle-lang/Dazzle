---
id: T-1360
title: What `if let` takes out of an optional reference in a list is the place, not the reference
milestone: M22
status: done
kind: bug
area: backend-c
filed: 2026-12-26
---

**Critical.** Found by running the programs of the audit of references and views again. Safe code, accepted, that wrote through a wrong address:

```dz
let mut o = List<(&mut List<i32>)?>()
o.push(&mut a)
if let &mut x = o[0] { x.reserve(1000) }     // `x` was the slot of `o`, read as a list
```

An optional reached through a reference (an element of a list, `for &mut e in o`, a parameter `&(&T)?`) bound the address of
what it holds, though that is a reference already. An optional in a local did not. And the ownership check took `x` for a view of `o`
alone, by value and with `or` too, so `a` could be freed under what refers into it.

## Built

- One rule says whether the binding is the address of what the optional holds, for both.
- What `if let` and `or` take out of such an optional refers to what the reference kept there does, as T-1350 has it for `a[0]`.

## Where the code is

| What | Where |
|---|---|
| address or value | `binds_address` in `crates/dz_c/src/lower/coerce.rs`, asked by `ExprKind::IfLet` in `lower/into.rs` |
| what the binding refers to | `kept_reference` in `crates/dz_flow/src/ties/body/loops.rs` |
| Tests | `tests/errors/optional_references_in_containers.dz`, `tests/run/optional_references_in_containers` |
