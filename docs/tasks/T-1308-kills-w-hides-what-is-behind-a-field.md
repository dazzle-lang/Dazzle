---
id: T-1308
title: A clause that names a view struct whole hides what is freed behind its fields
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Safe code, accepted, whose caller reads freed memory. T-1306 let it through, and the audit found it:

```dz
view struct W { pub ps: (&mut List<i32>)? }
fn go(w: &mut W) kills w { if let &mut p = w.ps { p.reserve(1000) } }
```

`kills w` says `w` may be written over, which ends nothing its fields refer to, and the caller takes it so. With `ps` a `&mut List<i32>` the body was `DZ0415`; with an optional, a list, a map, an array
of optionals, or one of those in another view struct, it was not. (Asked for as "T-1307", which is another task.)

## Built

- **The callee.** What is freed behind a `&mut` that a view struct's field holds needs a clause that goes through a field: `kills w.ps`, `kills w.ps[*]@items`. It is asked of each such kill by itself, since one of
  the field or the struct whole in the same body, `w.ps = none` or `w = by`, stood for it: that hid it for a plain `&mut` field too.
- **One name for two things.** A place has no step for an optional's payload, so `w.ps` is both the slot and the list. A call that ends the list, and a write through the `&mut`, `p = List<i32>()`, add
  a made-up place behind it, as T-1306 does for a parameter.
- **The caller.** `grow_first(&mut w.all)`, whose clause is `kills all@items`, ends what the elements of `w.all` refer to, as it does for a list in a local; T-1358 had it end the list's memory alone.
- **Where the caller cannot see the body**, a whole kill of a view struct ends what its fields refer to: through a trait object, a type parameter whose bound has a method that kills, a base with a `virtual`, and a
  function value. `kills self` is all that a trait can say, so an implementation for a view struct says `kills self.of`, and `by_a_trait(&mut w)` ends that. These were accepted too, whatever the field.
- An optional read out of an array of them in a parameter, `w.at[0] or return`, leads to where it is, where it led nowhere and nothing was said of it.
- **The body goes by what the caller counts**: `kills w.all` is enough for `w.all[0].of.reserve(1000)`, which was refused for want of `w.all[*].of`, and `kills o` for what is behind a map's `&mut`s, which no clause was.
- The help names a clause that compiles, tried with `dz fix` on every program below that is `DZ0415`. A view struct taken by value has none, and the help says to take a `&mut`; nor has a closure, whose clause is in its function type. It said `kills w` for a function that said `kills w`.

175 small programs written for it, under ASan with regions on and off; the audit's 916 differ in three, each losing a `DZ0415` it did not need.

## What is refused and need not be

`w.all.clear()` on a list of `&mut`s in a view struct, in the body that has the lists, ends its references into them: `clear` says `kills self[*]`, and the walk through a field cannot tell its elements from what
they refer to (T-1358). In a function that takes the `&mut W`, and for a list in a local, it does not.

## Where the code is

| What | Where |
|---|---|
| where a path goes, and which clause says what is behind it | `crates/dz_flow/src/ties/body/behind.rs`: `walk`, `is_behind_a_field`, `says_what_is_behind` |
| a callee that sees less than the view struct | `is_widened` there |
| the body held to its clause | the end of `analyse_assuming` in `crates/dz_flow/src/ties/body.rs` |
| what a call ends besides | `ended_in_elements`, `sees_a_type_parameter` in `body/views.rs`, called by `invoke` in `body/calls.rs` |
| the made-up place, as a clause names it | `ties` in `crates/dz_flow/src/ties.rs` |
| the clause the help writes | `through` in `report_kills`'s `needed`, `crates/dz_flow/src/ties/report.rs` |
| the test | `tests/flow/ended_through_a_view_structs_field.dz` |
