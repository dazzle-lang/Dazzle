---
id: T-1226
title: A constructor's `kills` clause is not checked as a method's is
milestone: M22
status: done
kind: bug
area: check
filed: 2026-12-24
---

**Low.** Found by the audit of ownership and memory of 2026-12-24 (MO-08). `pub Entry(n: i32) kills LOG { … }`, with `LOG`
private to the module, was two `DZ0436`, "the ownership check cannot follow this: the body's tie paths do not
resolve"; on a method the same clause is `DZ0563`, which says what to do. So was any other mistake in a
constructor's clause: a name that is nothing's, or a parameter it cannot change.

The checker made a constructor's signature anew for its body, with no clause.

**Done** (2026-12-25): the clause is the collected one's, so it is held to every rule a function's is, and what does
not resolve is reported there, once.

Tests: `tests/errors/constructor_clause.dz`, a mistake of each kind.

## Where the code is

| What | Where |
|---|---|
| a constructor's signature, for its body | `crates/dz_check/src/check/decls.rs`, `MemberKind::Ctor` |
| what is checked of a clause | `crates/dz_check/src/ties.rs`, `check` |
