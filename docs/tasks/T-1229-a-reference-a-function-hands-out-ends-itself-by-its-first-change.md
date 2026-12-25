---
id: T-1229
title: A reference a function hands out ends itself by its first change
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Medium.** Found by the audit of ownership and memory of 2026-12-24 (MO-10). `let q = w.pay()`, `-> &mut List<i32> in self`, then
`q.push(5)` and `q.push(6)`: the second was `DZ0413`. Where `q` is in `w` is not known, so a change through it is a kill of `w`
whole, and `q` is a view in `w`. The spec says that such a change "ends every **other** view into it" (§6.7), and
that is what it does now; no change of the language.

**Done** (2026-12-25): a write or a call that reaches what it changes through a local `&mut T`, directly, by fields or by an
index, does not end that local.

**Why it is sound.** What the write frees or changes is owned by what `q` refers to, or is it. A value owns nothing
that holds itself: a cycle goes through an `Rc`, whose kills are those of its shared root and end `q` as before. So the memory
`q` points at stays. A view kept *inside* what `q` refers to could be of the memory freed, so a `T` that may hold a view
is left as it was. A reference taken from `q` (`&q[0]`, `&mut q.names`) is another local, and ends. In
`docs/soundness-ties.md`, under the kills of a call.

Tests: `tests/run/reference_handed_out`, refused before in five places, and `tests/errors/reference_handed_out_ends_others.dz`:
another view, another reference by the same function, one taken from it, and the reference as its value is
assigned, moved or grown away. `tests/flow/result_in_own_bytes.dz` had pinned the refusal, of `h` out of
`hero_somewhere(w: &mut World) -> &mut Actor in w` after `h.pack.push(5)`: that is allowed now, as D-0155 has it ("a change
made through a reference never ends that reference"), and the sibling's text there still ends.

## Where the code is

| What | Where |
|---|---|
| the local a change is made through | `crates/dz_flow/src/ties/body/kills.rs`, `written_through` |
| what a kill ends | the same file, `kill_spelt` |
