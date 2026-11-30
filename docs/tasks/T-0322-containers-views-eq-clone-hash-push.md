---
id: T-0322
title: "Containers of views: Eq, Clone and Hash, and push's sends held for an owned T"
milestone: none
status: done
kind: feature
area: ownership
---

**Done 2026-11-30, r176.** `Eq`, `Hash`, `Clone`, `Search` and `Sort` for `List`, and
`Clone` for `Deque` and `HashMap`, are `impl<view T>`, their bodies unchanged; the ties walk
already followed a clone's views, to the text and not the original. `Extend` stays plain: it
copies a slice in with no `sends`. Text has no `Ord`, so a list of words still has no
`sort`; that is text's question, not this task's. And the homes walk counts a `view T`
parameter as memory again, so `push`'s body is held to `sends v to self`: taking the clause
away is `DZ0421` (tried). `-> T in x` answers for a `view T`'s home (`said_by_in`).

Left by [T-0313](T-0313-local-list-views.md) when [D-0136](../decisions/D-0136-container-may-hold-views-then-view.md)
(r175) let `List`, `Deque`, `HashMap`, `HashSet` and `SlotMap` hold views.

## Where the code is

| Piece | Where |
|---|---|
| `impl<T: Eq> Eq`, `Clone`, `Hash` for the containers, plain, so not for a view | `crates/dz_project/src/std/collections/list.dz` (~548–600), `deque.dz`, `hash_map.dz` |
| An implementation for a plain parameter not applying to a view | `impl_applies` in `crates/dz_check/src/impls.rs` |
| `DZ0422` not asked of a parameter that owns nothing or is a view (`only_views`), nor of a pair the ties walk saw sent (`view_sends`) | `report_homes` in `crates/dz_flow/src/ties/report.rs` |

**What it is.** Two things the decision left:

1. **A list of words has no `==`, `clone()` or `hash`.** Each container's `Eq`, `Clone` and
   `Hash` is `impl<T: …>`, which does not apply where `T` is a view. Writing each as
   `impl<view T: …>` needs its body to hold when `T` is one: `Eq` and `Hash` only read, so
   likely do; `Clone` builds a new container from the old one's elements, whose views the
   copy then holds, which the ties walk would have to follow.
2. **`push`'s own body is no longer held to `sends v to self`.** With `List<view T>` the
   homes walk does not see `v` handed to `self` (a `T` that may be a view is not memory it
   follows), so `report_homes` lets the clause stand for a parameter that may be a view.
   Callers read the clause, so placement is unchanged; what is lost is the check that
   `std`'s body does what its clause says, for an owned `T`. The fix is to walk such a body
   once as if `T` owned memory.

**Why it matters.** The first makes a list of words a second-class list; the second is a
check `std` had and lost.
