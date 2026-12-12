---
id: T-0570
title: A derived struct's methods read a base's private fields, even from another module
milestone: none
status: open
kind: bug
area: checker
---

Spec §4 says a private member is visible only to the struct's own methods, and `protected`
adds the structs that inherit from it. A derived struct's methods can read a base's private
field, bare (`m_id`) or as `self.m_id`, with no error, even when the base is in another module.
Code outside both structs gets `DZ0506` as it should. Enforced encapsulation is one of the
language's promises, so either the checker is wrong or the rule needs the user's call.

To reproduce: a struct `Base { m_id: i32 }` in one module, `struct Derived : Base` in another
whose method returns `m_id`; it checks clean.

| Where | |
|---|---|
| `crates/dz_check/` | where a field access checks visibility (`DZ0506`), for an inherited member |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
