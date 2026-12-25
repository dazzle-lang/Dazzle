---
id: T-1136
title: A view stored through a reference to a slice with no name is forgotten
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Safe code, accepted, that reads freed memory:

```dz
let mut a = [7, 7]
let mut p = &mut a[..]      // `&mut &mut []i32`: a reference to a slice with no name
{
    let mut b = List<i32>()
    b.push(5)
    p = &mut b[..]
}
println!("{}", p[0])        // heap-use-after-free
```

With a name for the slice, `let mut p: &mut []i32 = &mut a[..]`, it was caught. The same went round D-0226 with a guard's slice, by its block's end, by `let _ = g` and by a method's result, and a kill without a drop (`b = List<i32>()`) was missed too.

## Why it was missed

The walk held a view of `a` for `p`, since the slice in between had no name to hold one for. So `p = &mut b[..]` had nowhere to be recorded. The same question, *what is kept where this refers now*, was not asked in six other places:

- a view read through any reference (`p[0]`, `p.len`, `for x in p`, `let s: &[]T = p`, a call given `p`) was as it was when the reference was made;
- a store through a view struct's or a tuple's `&mut` was kept at the struct or tuple alone, not at what it refers to;
- what a body stored into a parameter's contents was checked against its `sends` and then forgotten, so the body itself read it after it had died;
- a call's arguments were compared by where each points, not by what each leads to: `f(&mut s, &mut b)`, with `s` a slice of `b`;
- `for p in [&mut s, &mut t] { p = b[..] }`, over an array of references: the name stood for what `s` and `t` view, so the store was kept in `a`;
- a view struct's constructor that writes through a reference it keeps, `r = to` and then `r = v`: the write was taken for one to the struct. `into` says where the struct points, and nothing said that the caller's `s` now holds `v`. The same let one clear the caller's list with no `kills`.

`docs/soundness-ties.md` had the claim, "the set of origins includes every place the view could point into", and argued it for joins, loops and indices. It never said where the set comes from when a view is read through a reference. It says so now, in sections 2, 5 and 7.

## Built

- A slice, a `&str`, a `&cstr` or a closure made at a `&mut` has a made-up local, as other temporaries do.
- A parameter's contents have one too, for as long as the body is walked.
- A write through a reference reaches every place it may refer to, and takes out what was there only where one whole local is all it can mean.
- A read through a reference takes what is there, and what is dead there is `DZ0413`.
- A call whose one input leads to what it may end through another is `DZ0413`; so is a view struct's method that ends through one field what another views. In a `parallel` block it is `DZ0424`.
- A constructor that puts a view where one of its references refers is refused (`DZ0421`), since it has no way to say `sends`; one that ends what a reference refers to says `kills` (`DZ0415`).
- `sends s to p`, with `s` a parameter taken by value, is refused where what is sent is `s`'s own memory, which dies with the call.

Not reached by any spelling, since other rules refuse them first: assigning to a part of a `&mut` of a temporary tuple, struct or array (`DZ0507`), `replace` and `take` of a view (`DZ0517`), and a closure that stores a view of its own (`DZ0421`).

`tests/flow/view_stored_through_a_reference.dz`, `view_led_to_by_a_reference.dz` and `view_led_to_by_a_call.dz` hold the ways round it that were tried, each refused; `tests/flow/parallel_through_a_reference_to_a_view.dz` the races; `tests/run/view_stored_through_a_reference` what stays valid. The random programs of `tools/fuzz_mix.py` write a view stored through a reference now. With the compiler of before, seeds 92000 to 92011 found it twice.

## Where the code is

| What | Where |
|---|---|
| what is kept where a reference refers, read and written | `crates/dz_flow/src/ties/body/stored.rs` |
| the made-up local of a slice made at a `&mut` | `view_made` in `crates/dz_flow/src/ties/held.rs` |
| a call's inputs and what each leads to | `reached_by` in `stored.rs`, `led_into_a_kill` in `body/calls.rs` |
| an assignment through a reference | `StmtKind::Assign` in `body/stmts.rs` |
| a `parallel` block's calls | `led_accesses` in `body/parallel.rs` |
| the argument | `docs/soundness-ties.md`, sections 2, 5 and 7 |
