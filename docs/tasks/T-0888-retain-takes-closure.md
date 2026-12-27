---
id: T-0888
title: `retain` takes a closure
milestone: M12
status: done
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 5.

**Closures for `retain`.** `List`, `HashMap`, `HashSet` and `SlotMap` take a plain `fn`, so `xs.retain(fn(e) { return e.id != id })` is refused, while `sort_by` takes a closure.

## What was done

`keep` is a `view fn` in all four, the type `sort_by` takes, with the clauses `retain` had (`kills self@items, self[*]`). A plain
function converts to one, so no call changed. Nothing in the checker did: the call's kill of the collection and the closure's captures
already meet as any argument's do.

- **`HashMap` and `HashSet` walk their own slots.** They shared `retain_with<Q>`, handed the function behind a reference and a second
  function to call it, since a plain `fn` could not capture. It is gone, with `ask_entry` and `ask_element`. `#[no_heap]` can
  follow the function now, so a map's or a set's `retain(is_old)` is accepted there. A closure is not, in `retain` or `sort_by`: a
  function value must be known by name there (§14.6).
- **Refused**: the collection captured, by name, by `self` or its method, by a reference, a slice or an element taken before, by a closure
  in the closure or one bound first, by what holds it, through a function that hands the closure on or a view struct that keeps
  it (`DZ0420`, `DZ0413`); changed through another `Rc` to it (`DZ0420`) or as a static (`DZ0568`); and the element kept, in a
  local, a list, a field, an array, or as a view into it (`DZ0421`).
- **Allowed**: reading it as a static or through another `Rc`, which captures nothing of it. A list then holds what was kept so far, and
  a map every entry not yet dropped (T-0832).

As before, a closure or a function may not grow what a map shows it, `v.push_str("!")` (`DZ0568`): `retain` does not say it kills that.

## Where the code is

| What | Where |
|---|---|
| the four `retain`s | `crates/dz_project/src/std/collections/list.dz`, `hash_map.dz`, `hash_set.dz`, `slot_map.dz` |
| `sort_by`, which it follows | `crates/dz_project/src/std/collections/list.dz` |
| a closure's captures against a call's kills | `crates/dz_flow/src/ties/body/calls.rs` |
| the tests | `tests/run/retain_closures`, `tests/errors/retain_closure_reaches_its_collection.dz`, `tests/errors/retain_closure_keeps_what_it_is_shown.dz` |
