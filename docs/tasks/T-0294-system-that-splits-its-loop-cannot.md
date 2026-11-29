---
id: T-0294
title: A system that splits its loop cannot be a function value: a function type has no lends
milestone: M19
status: done
kind: design
area: concurrency
---

## Done (2026-11-29)

Function types say `lends` ([D-0129](../decisions/D-0129-function-type-says-lends.md), r169).
`tests/run/parallel_systems` keeps a system that splits its loop in a list and steps it,
clean under ThreadSanitizer. The bench's own `movement` stays serial: whether its halves
should compare a parallel Dazzle with serial C++ and Rust is
[T-0295](T-0295-ecs-battle-separate-fight-write-other.md)'s.

## The task as written

**Found on 2026-11-29**, building M19's proof. `tests/bench_programs/ecs` registers its
systems as function values (`world.add_system(movement)`, a `List<fn(w: &mut World) kills
w>`). A `movement` that loops with `parallel for` over `world.query2<Position, Velocity>()`
must say `lends world` (DZ0425), and a function that lends cannot be a function value
(DZ0428, spec §22.12, D-0119). So no registered system can split its loop, and the proof as
§19 words it cannot be built on the program as it is written.

The queries are ready for it: `Query` and `Query2` in the bench's library implement
`ParallelIterate`. Calling `movement` by name from the step loop, which keeps the system
order, checked, gave the serial run's checksum on clang++ and g++ and was clean under
ThreadSanitizer on both.

## Proposed, for the user to decide

**A function type says `lends`, as it says `kills` and `#[main_thread]`**:
`fn(w: &mut World) kills w lends w`. A caller through the value knows what to put on the
heap and what to keep apart, which is all D-0119's refusal was for. A function that lends
less converts to a type that lends more; one that lends is refused where the type does not
say so (DZ0428 becomes that mismatch). The library's list of systems is then typed `fn(w:
&mut World) kills w lends w`, and `World::step` says `lends self`. It changes D-0119 ("a
function that lends is called by name"), so it is the user's call, with a §21 row.

**The other way, with no language change:** the ECS calls a system that splits its loop by
name and registers only the others. The proof passes, and an ECS library still cannot
schedule a parallel system, which D-0096 names as the direction ("registered systems,
scheduled automatically").

## Where the code is

| Piece | Location |
|---|---|
| The refusal | DZ0428; spec §22.12, `docs/decisions/D-0119-*.md` |
| What a function type carries today | `FnKills::Known` in `crates/dz_hir/src/ty.rs`; `fn_type_sig` in `crates/dz_check/src/ties.rs` |
| `lends` and its callers | the table in [T-0265](T-0265-lends-p-function-says-it-gives.md); `crates/dz_flow/src/placement.rs` (`lends_anything`) |
| The proof's program | `tests/bench_programs/ecs/src/main.dz`, `libs/ecs/src/world.dz` (`add_system`, `step`) |
