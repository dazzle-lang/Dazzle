---
id: T-1321
title: What goes behind a reference in a view struct is not said, and not placed
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found by the audit of references and views (RV-14) for a `drop`; a method and a function did it too. Safe code, accepted, that read
freed memory:

```dz
view struct Slot { pub out: &mut &[]i32  pub view: &[]i32 }
impl Drop for Slot { fn drop(&mut self) { out = view } }
```

with `out` outliving what `view` views. **Three causes.**

- A view of `self` put in `self` was taken to stay there. Behind a `&mut` that `self` keeps, it goes to somebody else. It is `DZ0421`
  now, `sends self.view to self.out` says it, and a `drop`, which takes no `sends`, may not. So for any view struct by `&mut`; for
  one by value, whose fields no `sends` can name, it is refused.
- A caller took no notice of a `sends` from one part of a value to another, nor of one from `self`. It follows both.
- What is **owned** and put through a view struct's `&mut` was placed where the struct is, and not where the list it goes to is. A
  `String` made in a function and pushed by `sink.out.push(s)` was in that function's own region, and the caller's list read it
  after. It is placed as `out.push(s)` places it now, through a method that says `sends s to self.out` too. Where no clause can say
  it, for a view struct by value, the caller builds what it gives on the heap, as T-0997 has it.

- **Written over** through the reference, `over.list = made()` in a block inside the list's, it was placed in the block, and the list
  read it after. It is placed no further in than each local the struct may have been lent (`put_in`).

**What moved.** No program of the corpus has a value placed elsewhere than before: the snapshot has the new tests' rows alone.

**One valid program would have been lost** by the second: `sends self to self.out` of a parser with a text and a list of words. A kill of
`self.out@items` was taken to end whatever `self` views, the text too, as nothing says which field views which. A `List` is in no
`String`, so the types tell those apart (`never_in`).

**What it refused too much of at first.** `for &x in it { out.push(x) }`, `sends it to out`, was said to hand `it` something: a list was
taken to write whatever its elements lead to. What a call writes is followed only as far as a `&mut` goes on (`kept_by`), so a
`List<&T>` keeps what it is pushed and no more. And a struct that hands on its own slice hands on no list it was lent.
`tests/run/gathered_references` has the shapes.

**Not closed here**, but by T-1324: `h.s = &[]` through a `&mut` parameter was refused as a view of `[]`; `none` and `""` were not.

## Where the code is

| What | Where |
|---|---|
| Whether a path leads behind a `&mut`, for views and for what is owned | `lent_at`, `goes_on`, `crates/dz_flow/src/ties/body/lent.rs` |
| A view put behind one, unsaid | `hold`, `ties/body/views.rs` |
| Which locals a call may put a view in | `kept_by`, `ties/body/views.rs`; `writes_through`, `ties/body/stored.rs` |
| A `sends` within one value, at the call | `hold_sent_within`, `ties/body/parallel.rs` |
| What a kill through a field reaches | `viewed_through`, `never_in`, `ties/body/views.rs` |
| Where what is owned goes: clauses, and regions | `homes_give`, `ties/body/homes.rs`; `put_in`, `ties/body/lent.rs`; `stored_into`, `region_assign`, `ties/body/regions.rs` |
| The message | `view_sends` in `crates/dz_flow/src/ties/report.rs` |
| Tests | `tests/errors/view_given_through_its_own_reference.dz`, `tests/run/through_a_reference_in_a_view`, which printed one line four times and crashed |
