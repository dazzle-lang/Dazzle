---
id: T-1180
title: A C member named bare in a method escapes every rule on C members
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (CT-01), and critical. A method on a C type, `impl Trait for c::Type`, that
named a field bare, `return b` for `return self.b`, was asked none of the rules of §15.2: it read a `bool` holding
2 out of a C union (undefined behaviour, and clang and gcc printed different answers), wrote the tag of a type with
`tags`, wrote a `const` member, and took a reference to a bit-field, a packed member or a packed array.

The rules look at an `ExprKind::Field`, and a bare name was a `Path` that became the field's node on its own.

## Where the code is

| What | Where |
|---|---|
| a bare name read as the `self.name` it is | `crates/dz_check/src/check/places.rs`, `spelled` and `bare_member` |
| where every read of one passes | `crates/dz_check/src/check/exprs.rs`, `expr_inner` |
| where every other question about a place does | `places.rs`: `place_mutability`, `describe_place`, `in_c_union`, `c_array_not_a_value`, `tagged_member`, `const_member`, `bitfield_of`, `bitfield_name` |

**Done** (2026-12-24). There is one spelling now: whatever reads or takes apart a place first turns the bare name of
a C type's field into `self.name`, so a rule on members written tomorrow has it too. A closure's as well, which
captures `self` for it, as `self.name` there does, and no longer a reference to the field, which a bit-field and a
packed member do not have. A Dazzle type's fields have none of these rules, and are left as they were.

Tried and refused, each with its code: a closure, a closure in a closure, a macro's argument, `println!`, a tuple, an
`if`, `.clone()`, a compound assignment, an element, a member of a struct in the union, a field holding a tagged type.

Tests: `tests/run/c_members.rs`, `a_c_member_named_bare_in_a_method_is_held_to_its_rules`; `tests/run/c_members` for
what stays allowed.
