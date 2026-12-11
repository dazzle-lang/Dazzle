---
id: T-0559
title: A switch on a payload reached through a reference wrote a copy
milestone: M8
status: done
kind: bug
area: codegen
---

**Met on 2026-12-11** in the roguelike's armoury (T-0138): `let g = &mut out.gear[at]` and then
`switch g.item.kind { case Weapon(&mut w) { w.attack = value } }` left every weapon's attack 0.
No diagnostic, no crash: the games just played with gear that did nothing, and the sim's
expected output changed.

**Why.** `dz_c`'s `switch` copied a subject that was not "simple" (a name, or a field of one)
into a temporary, `Kind t_4 = g->item.kind;`, and an arm's `&mut` binding pointed into the
copy. Through a local, `it.kind`, the subject was simple and the write went home; through a
reference, a `&mut` parameter's field or an element, it went nowhere.

**Done 2026-12-11.** A subject that is a C place (`is_lvalue`) is read through a pointer taken
once, `Kind* t_4 = &g->item.kind;`, so the arms read and write it where it is; a value that is
not a place still goes to a temporary. `tests/run/switching` writes a circle's radius through
`let f = &mut frames[0]` and through a `&mut Framed` parameter's field.

**A regression, fixed 2026-12-11.** The pointer was taken for any subject in a place, an
imported C enum's too: `switch e.type` in `examples/box2d` became `sokol_sapp_event_type* t
= &e->type`, where sokol types the field `sapp_event_type`, and MSVC's `/W4 /WX` refused it
(C4133); clang and gcc say nothing. Only a tagged union has a payload an arm can write, so only
a union is switched on through a pointer now, and anything else is copied as before. MSVC CI's
`every_example_builds` holds it: no compiler on Linux warns about it.

## Where the code is

| Piece | Location |
|---|---|
| A `switch`'s subject in C | `crates/dz_c/src/lower.rs`, `fn switch` |
| What is a C place | `crates/dz_c/src/lower.rs`, `is_lvalue` |
| The test | `tests/run/switching` (`framed 111`) |
