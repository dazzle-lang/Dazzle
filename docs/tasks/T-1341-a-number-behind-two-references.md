---
id: T-1341
title: A number in a container of references could not be read or added to
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Found at the start of the audit of references and views (RV-01). A `List<&i32>`'s element got by `&` is a `&&i32` to the
checker, though there is no reference to a reference (spec §5.2), so these were refused:

- `for &x in l { n += x }`, `x == 3`, `if let &x = l.get(0) { n += x }`, `n += l[1]`, `let q = &l[1]  n += q`;
- `l.get(9) or 0`;
- `l[0] = 5` and `for &mut x in l { x += 5 }` on a `List<&mut i32>`.

## Built

A value is read through as many references as there are, wherever one was. `x += 5` and `x = 5` write the number; `x = r` still replaces
the reference the container keeps, as `l[0] = r` does.

The type stays a `&&i32` inside the compiler: the ties check needs it, to know what the element views.

## Where the code is

| What | Where |
|---|---|
| Reading through | `read_to` and `read_operand`, `crates/dz_check/src/check/access.rs` |
| Where a type is wanted | `expr`, `crates/dz_check/src/check/exprs.rs` |
| `or` | `or_copies`, `or_copied`, `crates/dz_check/src/check/or_clause.rs` |
| `=` and `+=` | `StmtKind::Assign`, `crates/dz_check/src/check/stmts.rs` |
| The test | `numbers`, `tests/run/references_in_containers` |
