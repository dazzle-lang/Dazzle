---
id: T-1181
title: A switch on a tagged C type in an untagged C union needs no unsafe
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (CT-02), and critical. `switch o.v`, where `v` is a type with `tags` and `o` a C union
without, was accepted with no `unsafe`, though nothing says the bytes of `o` are a `Val`: it read a `bool` of 2.

The `switch` reads `o.v.kind` and `o.v.flag` as vouched for, and said so by the span of the place it made up, which
was the span of `o.v` too. So `o.v` was vouched for as well. Two more of the same were found:

- **Every token a macro writes has one span**, the invocation's, so in `xs[(o.v.flag as i32) as usize] = 3`, written by a
  macro, the read of `flag` was taken for the member being assigned, and asked no `unsafe`.
- **A struct whose tag is beside a union with a name** (`Msg.kind`, `u.disc`) was not among the types some bits are no
  value of, since its members are in a union, which any bits are. So `let m = o.m` out of a union was allowed, and
  `switch m` then read a member no one had vouched for.

## Where the code is

| What | Where |
|---|---|
| what is done with a member | `crates/dz_check/src/check.rs`, `MemberUse` and `Body::member_use` |
| set for the target of an assignment | `crates/dz_check/src/check/stmts.rs` |
| set for a `switch`'s own reads | `crates/dz_check/src/check/tagged.rs`, `tag_of`, `tagged_payload` |
| taken, and asked | `crates/dz_check/src/check/exprs.rs`, `expr_inner` and the `Field` arm |
| which types some bits are no value of | `crates/dz_check/src/lib.rs`, `invalid_values` |

**Done** (2026-12-24). Whether a member is read, written, only reached into or vouched for is told to the next expression
checked, which takes it on entry, in place of two spans compared. A vouched member says how many members it is in, so what
is around the subject is read as any place is.

Tests: `tests/run/c_members.rs`, `a_switch_vouches_for_nothing_around_its_subject`; `tests/run/c_members`.
