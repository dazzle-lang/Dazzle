---
id: T-0574
title: `(^T)?` is accepted as a parameter type
milestone: none
status: done
kind: bug
area: checker
---

Spec §5.6 and D-0138 (point 5) say an optional pointer is not a type: a `^T` may already be
null. `fn f(p: (^i32)?)` is accepted.

## What was done (2026-12-12)

Not only as a parameter: `(^T)?` was accepted as a field, a result and a `let`'s type too.
Nothing in `std`, the examples or the corpus wrote one. It is now `DZ0907`, the code of the
same rule for a `Nullable` type (`Box<T>?`): an optional over a type that can already be
empty. The message says the pointer may already be null, and the help points at `(&T)?` for
a safe reference or nothing. `own ^T`, which may be null too, is refused the same way; `own
^T?`, an owning pointer to an optional, is another type and unaffected. `dz explain DZ0907`
says so.

The written optionals were recorded only when their inner type was named or a parameter,
for the `Nullable` check, which needs every `impl` collected first; a pointer is recorded too
now, and checked there. One diagnostic for each written type, however often the signature is
lowered.

| Where | |
|---|---|
| `crates/dz_check/src/lib.rs` | `lower_type_inner`'s `TypeKind::Optional`: what is recorded; `refuse_optional_nullables`: the check |
| `crates/dz_diag/explain/check.md` | DZ0907's explanation |
| `tests/errors/optional_pointer.dz` | the four places, and the forms that stay right |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
