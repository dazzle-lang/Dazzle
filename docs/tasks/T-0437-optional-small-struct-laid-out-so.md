---
id: T-0437
title: An optional of a small struct is laid out so clang stalls reading it back
milestone: M15
status: done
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

## Done 2026-12-28 (r518)

Neither the order nor how it is written was the cost. The flag is a byte with three of padding after it: clang writes the byte, then the padding
in one or two stores (a compound literal zeroes it), and the caller reads all four at once, so the processor has to wait for the stores to finish.
Rust keeps such a flag as wide as what follows. The flag before a struct, a tuple or a union that has something aligned to four bytes is now a
`uint32_t`, in room that was padding. A number keeps a `bool`: its optional comes back in a register, and the wider flag did nothing for it.

| Tried (clang -O2, a function called through a value, ms) | flag a byte | value first | flag four bytes |
|---|---|---|---|
| two `f32` returned and added up, no LTO | 24.4 | 26.1 | 6.0 |
| the same, Dazzle's release build (thin LTO) | 6.2 | | 6.2 |

So it is for the C that is not optimised across files: a static library (`output = "static-lib"`), a web build, and a compiler that cannot. With
thin LTO clang did not read the two together here, and nothing says it never will.

The whole programs, `bench_ab` on Windows with clang, gcc and cl, are the same: 0.96x to 1.02x in time, no difference in peak memory or page
faults. (`astar` first showed 0.754x with clang. It was `dz` building the side before without link-time optimisation, T-1502: the same compiler on both sides
showed 0.785x, and built alike the two take 293 ms.)

| Piece | Location |
|---|---|
| Which optionals have the wide flag | `flag_type` in `crates/dz_c/src/glue.rs`, used by `types.rs` and `header.rs` |
| A C program that reads one | `goal` in `tests/library` |
