---
id: T-1137
title: A view struct whose only view is a tied raw pointer is returned tied to nothing
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Safe code, accepted, that reads a stack slot after its block has ended, found while T-1124 was tested:

```dz
view struct Lent {
    raw: ^mut Device
    tie @list = raw
    pub Lent(list: &mut Device into @list) { raw = list }
}

fn lend(d: &mut Device) -> Lent {
    return Lent(&mut d)
}
```

`o = lend(&mut d)` in a block, then `o.show()` after it. `lend` needed no `in`, and writing `in d` was `DZ0565`, "points into nothing", so it could not be said either.

## Why

`dz_check::ties::holds`, which says whether a type holds a view, looked past every raw pointer in a field, since one says nothing of what it views. A `tie` on the field does say it, and nothing asked. The ownership walk had half of it: a `Lent` made and used in one body was followed.

The walk also took what such a pointer refers to as memory *behind* the place it was made from, so `d.text = …` left a view of `l.device().text` alive. It is the place itself.

## Built

- A raw pointer in a view struct that a `tie` names counts as a `&mut` does wherever a view is asked for: results (`DZ0439`, `DZ0570`, `DZ0571`), `sends`, `into`, containers, traits, function types.
- What is read through it ends with what it reads.
- §15.2's advice, `tests/run/lent_handle` and `tests/errors/lent_handle_not_replaced.dz` write the `tie`. T-1124's advice without one let the struct be kept past the device with nothing checked.
- Whether a view struct may hold an untied raw pointer at all is open, for the owner: D-0240.
- `let xs: List<i32> = []` was two errors, that nothing said what an element is and that an array is no `List`. It is the second alone now, which says what to write (`DZ0501`).

`tests/flow/tied_pointer_is_a_view.dz` keeps one past its owner by each way tried: a function, a method, an optional, a list, a tuple, an array, another view struct, a literal, a text read out of it. `tests/errors/tied_pointer_says_where.dz` has the signatures that must say it. `tests/run/tied_pointer_is_a_view` holds what is valid.

## Where the code is

| What | Where |
|---|---|
| whether a type holds a view | `holds` and `names_field` in `crates/dz_check/src/ties.rs` |
| a tied pointer read from a view struct | `Analysis::field` in `crates/dz_flow/src/ties/body/places.rs` |
| a result `in` one of its ties | `through_view_field` in `crates/dz_flow/src/ties/body/views.rs` |
| `[]` where no array is wanted | `no_empty_array` in `crates/dz_check/src/check/aggregates.rs` |
