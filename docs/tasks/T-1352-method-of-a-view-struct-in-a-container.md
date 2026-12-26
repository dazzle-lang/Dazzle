---
id: T-1352
title: A method of a view struct kept in an array or a field gives a view of the struct, not of what it views
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** RV-25 of the audit of references and views. Safe code, accepted, that reads freed memory, with `at(&self) -> &i32 in self.v`:

```dz
let mut l = nums(3)
let h = [P{ v: &l[0] }]
let x = h[0].at()
l.reserve(1000)
println!("{}", x)
```

So `in self`, for a view struct in another, `h.p.at()`, and for one in a list or a map where the result goes straight on: `f(h[0].at(), &mut l)`, `o.push(h[0].at())`.

Found while fixing it, and as bad: a view struct that the body itself put in a parameter. `ps.push(P{ v: &l[0] })`, `ps` a `&mut List<P>`, then `ps[0].at()`, `let p = ps[0]` or `&ps[0]`,
and a kill of `l`.

The other side: `ps[0].at()`, then `ps.clear()`, was refused, though the result is in what `ps[0]` views (D-0093). It is accepted now, and the result may outlive the array, the list, the map or the struct.

## Built

- What a view struct at a place views is what is kept at that place, whether it is a whole local, a field or an element.
- What this body stored in a parameter is among what a method called on something in the parameter gives, and what an element or a copy read out of it is.

## Where the code is

| What | Where |
|---|---|
| `in self` | `what_it_views` in `crates/dz_flow/src/ties/body/views.rs`, `in_what_it_views` in `stored.rs` |
| `in self.v` | `through_view_field` in `views.rs` |
| what is stored in a parameter | `contents` in `stored.rs`; read in `call_inner` (`calls.rs`) and at `ExprKind::Index` and `ExprKind::Ref` in `exprs.rs` |
| the tests | `tests/errors/method_of_a_view_struct_in_a_container.dz`, `tests/run/methods_of_kept_view_structs` |
