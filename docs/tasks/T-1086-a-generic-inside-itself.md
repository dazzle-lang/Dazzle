---
id: T-1086
title: A generic inside itself was answered as the outer one: `List<List<Rc<i32>>>` was `Send`
milestone: none
status: done
kind: bug
area: generics
filed: 2026-12-24
---

Found while testing T-1085. Whether a type is `Send`, `Share`, `Clone` or copied is read off what it
holds, with a guard for a type that holds itself. The guard kept declarations, not types, so the
inner `Wrap<String>` of a `Wrap<Wrap<String>>` was the outer one met again, which answers "nothing
against it". In safe code:

- `let b = a` of a `Wrap<Wrap<String>>` copied it, and its text was freed twice.
- A `List<List<Rc<i32>>>`, a `Box<Box<…>>` or a map of maps was `Send` and `Share`.
- A `List<List<T>>` was `Clone` where `T` is not.

One guard of whole types now, `walk.rs`, for all seven walks. A type found to have nothing against it
is not looked into again in the same question, since the types of a syntax tree reach one another by
more ways than can be followed. One that holds itself with an ever larger argument is answered the
careful way, by the bound `DZ0536` has.

`dz check` on `examples/roguelike` takes what it did (1.5 s of processor time either way). Sixty structs
that each hold lists of four others, every one sent and cloned, go from 0.2 s to 0.4 s.

Tests: `tests/errors/nested_generic_crosses.dz`, `nested_generic_moved.dz`,
`tests/run/nested_generics`, and a case in `typed` and `typeerrors`.

## Where the code is

| What | Where |
|---|---|
| The guard, and when a type has no end | `Walk`, `endless` in `crates/dz_check/src/walk.rs` |
| Copied, cloned, any bit pattern a value | `copyable`, `clones_itself`, `invalid_values` in `lib.rs` |
| `Send`, `Share`, the main thread's drop, a `view fn` inside, the `Rc`s reached | `crosses`, `dies_on_main_thread`, `holds_view_fn`, `collect_handles` in `threads.rs` |
