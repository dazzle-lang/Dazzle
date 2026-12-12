---
id: T-0570
title: A derived struct's methods read a base's private fields, even from another module
milestone: none
status: done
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

## What was done (2026-12-12)

The checker was wrong; §4 is clear, and its table says a private field is visible only in its
struct's own methods, `protected` adding those that inherit. Three holes, each a different
path:

- **`self.m_id`**: a derived struct's fields begin with copies of its bases', so the field was
  found on the derived struct and checked as the derived struct's own, which its methods see
  all of. It is now checked against the struct that declares it, `field_declarer`.
- **`Derived{ m_id: 5 }`**: a literal's fields, the same way.
- **bare `m_id`**: worse than the task said. The resolver puts every base field in scope for
  the checker to judge, and the checker's binding of `self`'s fields already left the private
  one out, so the name fell through to a path lookup that failed without a word: `dz check`
  was clean and `dz build` failed with DZ0801, "a gap in the compiler, please report it". A
  bare name that is a field of `self` not in scope is now reported as DZ0506 there.

When the code is in a type that inherits from the field's struct, the help says `protected`
is what opens it to them, not `pub`.

No example, run program or bench program read a base's private field.
`tests/errors/private_base_field_from_derived.dz` refuses the three forms and a read from
`main`, and lets the base's `protected` and `pub` fields, bare and through `self`, and the
base's own reads through; `typeerrors` has `Peeker : Sealed`, and `typed`'s `Circle` reads
its base's `protected` field through `self` too.

| Where | |
|---|---|
| `crates/dz_check/src/lib.rs` | `field_declarer`: the struct a field of `sym` was declared in |
| `crates/dz_check/src/check.rs` | `check_member_visible` (DZ0506 and its help); its callers for a field access and a literal's fields |
| `crates/dz_check/src/check.rs` | `path_expr`: a bare name that is a field of `self` its method may not see |
| `crates/dz_check/src/check.rs` | where a method's `self` fields are bound, filtered by `declared_in` and visibility |
| `crates/dz_resolve/src/walk.rs` | a struct's methods get every base field in scope; an `impl` block's do not (T-0610) |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
