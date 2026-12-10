---
id: T-0543
title: Two Rcs that cannot hold one value are refused in a parallel block as if they could
milestone: none
status: open
kind: design
area: ownership
---

Asked for by the user on 2026-12-10, who expected this program to build:

```dz
struct Counter {
    pub value: i32
}

fn increment(c: &mut Counter) {
    c.value += 1
}

fn main() {
    let mut left = Rc<Counter>(Counter{ value: 1 })
    let mut right = Rc<Counter>(Counter{ value: 2 })

    if let &mut a = left {
        if let &mut b = right {
            parallel {
                increment(a)
                increment(b)    // error DZ0424: both write `Rc<Counter>[*]`
            }
        }
    }
}
```

**Where the code is**

| Piece | Where |
|---|---|
| A guard on an `Rc<T>` re-rooted at one shared place per `T` | `shared_root` and the `Guarded` case in `crates/dz_flow/src/ties/body.rs` ([T-0124](T-0124-two-rc-may-hold-one-value.md)) |
| The `parallel` conflict, DZ0424 (`codes::PARALLEL_CONFLICT`) | reported in `crates/dz_flow/src/ties/report.rs` (~332, ~981); [T-0266](T-0266-rc-or-weak-in-parallel-block.md) put `Rc` into the check |
| Tests that pin the refusal | `crates/dz_driver/tests/aliasing.rs`, `tests/flow/rc_shared_value.dz` |
| The rules | spec §14.5 "Any two `Rc<T>`s may hold one value", §22.4; D-0094 point 2, D-0154 |

**What it is.** The refusal is the rule, not a bug. `if let &mut` on an `Rc` takes a count,
not a borrow flag, so nothing at run time stops two guards reaching one value; §14.5 and
§22.4 therefore take the value of every `Rc<T>` of one `T` as one place (option A of
T-0124). Here, though, the two handles cannot share a value: each is made by
`Rc<Counter>(…)` in this function and never copied, cloned, lent, stored or turned into a
`Weak`. So this is a false positive. §14.5 calls such refusals rare, but in a `parallel`
block they are not: two handles of one type, each written by its own call, is the normal
case, and the only fix today is to not use `Rc`.

**What it would take.** A choice, and a language change (§14.5, §22.4, a §21 row, a
decision revising D-0094's point 2):

- **A. Handles known to be alone.** An `Rc` local made by the constructor, and not copied,
  cloned, lent as `&mut`, given away, stored, or turned into a `Weak` before the guard, is
  the only owner of its value, so its value is a place of its own. No run-time cost. Covers
  this program and most code where the `Rc`s are made in the same function. It does not
  cover handles that came from a field, a parameter or a list, which is most real code.
- **B. A guard that proves two handles apart.** A std function or a two-handle `if let` that
  compares the handles' pointers and binds both only when they differ (like Rust's
  `get_many_mut`), with an `else` for when they do not. One compare per use, written by the
  user where it is needed, and it covers handles from anywhere.
- **C. Keep the rule** and say the workaround in §22.4: values written in parallel are
  owned directly, or kept in a `List` or `SlotMap` whose elements are apart (T-0168).

A and B can be built together: A needs nothing written, B covers the rest.
