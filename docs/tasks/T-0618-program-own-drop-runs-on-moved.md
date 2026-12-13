---
id: T-0618
title: A program's own drop runs on a moved-from value, so a guard with no fields runs twice
milestone: none
status: done
kind: design
area: ownership
---

§6.4 (D-0116): "A move runs none of the program's code. So running the moved-from value's
`drop` is always safe, and always a no-op for the resource." §6.5 and D-0143 run it on every
moved-from value, a returned local included. That holds only when `drop` tests a field whose
reset value means "nothing". A guard with no fields, a counter, or a handle whose reset value
is a real one (fd 0) runs its effect twice:

```dz
struct Zone {}
impl Drop for Zone { fn drop(&mut self) { profiler::end_zone() } }

fn zone(name: &str) -> Zone {
    profiler::begin_zone(name)
    let z = Zone{}
    return z        // z is moved, reset and dropped: end_zone runs here
}                   // and again where the caller's Zone goes out of scope
```

C++ also destroys moved-from objects, but its move constructor marks the source. Rust and
Swift (`~Copyable`) never drop a moved-from value. D-0143 weighed a returned local whose
`drop` prints, not a guard.

**Decided, 2026-12-13, by the user: the first option, as Rust does it.** A program-written
`drop` never runs on a moved-from value; whether a value is moved is known at compile time,
and a flag is kept at run time only where a move happens on some paths and not others. A
returned local is handed to the caller and not dropped. D-0143's reason, that C++ compilers
chose whether to elide the copy, went with the C++ backend: the C is ours. With it, as
Rust's E0509: moving a field out of a value whose type has a `drop` of the program's is an
error, fixed with `take` or `replace` (check first whether that is already the rule).
`std`'s drops are skipped as now. Reverses D-0116's "always safe to run" and D-0143.

**To settle (the user's call):** never run a program-written `drop` on a moved-from value
(a drop flag only where a move is conditional; `std`'s drops may still be skipped as now), or
keep the rule and say in §6.4 that a `drop` must test a field. Either reverses or narrows
D-0116 and D-0143: a §21 row.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/06-value-semantics-ownership-copy.md`, §6.4 and §6.5 | the rule |
| `docs/decisions/D-0116-*`, `docs/decisions/D-0143-*` | the decisions it would change |
| `crates/dz_c/src/lower.rs`, `find_moves`, `drop_local`, `drop_parts`, `clear_moved_flag`, `flags_under` | the drop flags, and the drop of a value a field was moved out of |
| `crates/dz_c/src/lower.rs`, `returned`, `nrv_local` | a returned local handed over, not dropped |
| `crates/dz_c/src/glue.rs`, `drop_order` | the order a struct's or tuple's drop drops its parts |
| `crates/dz_flow/src/lib.rs`, `refuse_move_out_of_drop` | `DZ0440` |
| `tests/run/moved_drops`, `tests/flow/move_out_of_drop.dz` | the tests |
