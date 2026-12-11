---
id: T-0543
title: Two Rcs that cannot hold one value are refused in a parallel block as if they could
milestone: M19
status: done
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

**Done on 2026-12-11** (D-0164, r255): whole-program birthplaces, below; the user's program
builds and runs.

**Where the code is**

| Piece | Where |
|---|---|
| The birthplace analysis: cells, flows, the pool, the fixpoint | `crates/dz_flow/src/births.rs` |
| Each type a function writes, with its birthplaces; `RcWrites.births` | `crates/dz_flow/src/rc_writes.rs` |
| A guard's value under `root.Storage.Element(b)`, `birth_step`, `shared_births`, `Access.births`, `clash`, `meets_shared`, `rc_values_written` | `crates/dz_flow/src/ties/body.rs` |
| The cases | `tests/flow/rc_birthplaces.dz` |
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

## Built: birthplaces over the whole program (2026-12-11)

The user ruled out B ("very Rust-y") and a `Mutex` inside `Rc`, and asked whether the
language could track the `Rc`s; whole-program tracking was tried, compile time measured, and
the user settled it (D-0164).

- **`crates/dz_flow/src/births.rs`**: every `Rc<T>(…)` is a birthplace. Cells are handle
  locals (a reference local stands for what it points at), struct fields declared as
  handles, keyed by the declaring struct, and the results of bodies called only by name
  (free functions, constructors, non-virtual methods, none made into a value). One pass per
  body records flows; anything else sends the handle to the pool, and a cell written where
  the walk does not see takes the pool in. The pool always holds `UNKNOWN`. A worklist
  fixpoint over bitsets.
- **`rc_writes.rs`**: `Writes.rcs` carries each type's birthplaces; `RcWrites.births` holds
  the analysis, so every walk given the whole program gets it, and its fingerprint is in the
  body cache's key.
- **`ties/body.rs`**: a guard's value is `root.Storage.Element(b)` for each birthplace `b`
  of its handle (`birth_step`), so two birthplaces are apart as two literal indices are;
  `Access.births` holds the birthplaces an argument reaches, and two accesses through `Rc`s
  meet only when their types meet and their birthplaces do. A call that writes kills only
  its birthplaces' values. With no whole program (a help's trial, placement) every `Rc<T>`
  is still one place.
- **Tests**: `tests/flow/rc_birthplaces.dz` holds the two programs now accepted and seven
  still refused (a clone, one helper made both, a list's elements, a field assigned from
  another, a closure, a generic function, a swap through `&mut`).

Not covered: context. A helper given `&rc` that writes through it writes the birthplaces of
every handle any caller gives it, so `bump(&left)` beside `bump(&right)` is still refused.
Telling callers apart is a task of its own if programs need it.

### Compile time (2026-12-11, Linux, release builds, `dz check`, median of 11 alternating runs)

| Program | Lines | Before | After | |
|---|---|---|---|---|
| `examples/roguelike` | 5,782 | 188.0 ms | 188.7 ms | 1.003 |
| `examples/sdl3` | 1,257 | 165.6 ms | 165.7 ms | 1.000 |
| `ecs_frames` | 887 | 81.7 ms | 81.8 ms | 1.002 |
| `json` | 757 | 58.9 ms | 58.6 ms | 0.996 |
| `examples/ecs` | 495 | 70.0 ms | 71.0 ms | 1.015 |
| stress, all `Rc`, 1,000 functions (5 runs) | 12,600 | 278.1 ms | 324.5 ms | 1.167 |
| stress, 3,000 functions (5 runs) | 37,800 | 1,138.6 ms | 1,324.9 ms | 1.164 |

The stress program (`gen_rcstress.py`: every function makes an `Rc`, stores handles in fields
of one of N/10 structs in one `World`, and hands them on) first took 8 and 45 times as
long: a call that writes killed one place per birthplace it may write, thousands through a
`&mut World`. Now it kills only the birthplaces this body's guards hold (`shared_births`),
and what a struct reaches is worked out once per struct (`Births::by_struct`). The analysis
itself is about 1% of the stress program's time; the rest of the 16% is the walk carrying a
view per birthplace for guards whose handles may come from several.
