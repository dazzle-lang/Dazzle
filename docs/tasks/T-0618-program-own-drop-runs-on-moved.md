---
id: T-0618
title: A program's own drop runs on a moved-from value, so a guard with no fields runs twice
milestone: none
status: open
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
| `crates/dz_c/src/lower.rs`, drops at scope end | not yet located |
