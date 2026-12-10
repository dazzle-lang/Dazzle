---
id: T-0437
title: An optional of a small struct is laid out so clang stalls reading it back
milestone: M15
status: open
kind: feature
area: codegen
---

**Found by T-0301 on 2026-12-06.** An optional is emitted as `struct opt_X { bool has; X
value; }`. For `Entity` (two `u32`s) that is 12 bytes with the value at offset 4. The ECS
query's `Fetch::entity_if` returned an `Entity?` once a row through every storage, and with
clang the battle ran 7.8x `query2`'s time, at 1.35 instructions a cycle against 5.8: the
optional was written field by field and read back as a whole, a store-forwarding stall each
time. gcc was hit far less. Replacing the optional with a sentinel entity (`NOBODY` in the
bench library's `query.dz`, until T-0436) took it to 1.7x, so the layout is what costs, not
the logic.

A Dazzle program should not have to know this. Options to measure:

- Put `has` after `value` (`{ X value; bool has; }`), so the value starts at offset 0 and a
  read of the value alone, the common case, is one aligned load of what was stored.
- Return a small optional the way it is read: write the whole struct with one compound
  literal rather than `o.has = …; o.value = …;`.
- A niche, where the type has one (a reference's null), so the optional is the size of the
  value. That one changes the C ABI of a Dazzle function returning one, so check §16.

Done when a function returning an `Entity?` in a hot loop costs what the sentinel version
costs, on clang and gcc: a small program in `tests/bench_programs` or a micro-benchmark beside
the ECS one, measured before and after.

## Where the code is

| Piece | Location |
|---|---|
| An optional's C struct | `crates/dz_c/src/types.rs` (`struct {name} {{ bool has; {v} value; }}`) |
| The runtime's own optionals | `crates/dz_c/src/runtime.rs` (`opt_str`, `opt_f64`, …) |
| Where it showed | `tests/bench_programs/ecs/libs/ecs/src/query.dz` as T-0301 committed it (96da5a70): `Fetch::entity_if`, `NOBODY`; T-0436 replaced both with a slice of the walked storage's entities. To reproduce, return an `Entity?` from `entity_if` there |

**Measured 2026-12-10, no gain now.** The value first (`{ X value; bool has; }`, with the two
optionals built by position, `str::from_utf8` and `char::from_u32` in `lower.rs`, written with
named fields) changed nothing measurable with clang: ecs 125.0 to 124.6 ms, raytrace 466.8 to
466.5, short_threads 369.9 to 371.2, 15 runs each. T-0436 took the `Entity?` out of the
ECS query's hot loop, so nothing in the suite returns a small optional per element any more;
the micro-benchmark this task asks for is still the way to judge it.
