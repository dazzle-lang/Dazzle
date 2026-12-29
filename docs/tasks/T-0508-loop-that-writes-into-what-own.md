---
id: T-0508
title: A loop that writes into what an own pointer holds reads that pointer again after every write
milestone: M15
status: open
kind: feature
area: codegen
---

**Found by T-0487 on 2026-12-09.** A loop over a container's elements, as the C has it:

```c
for (...) { self->m_data[i] = self->m_data[j]; }
```

The C is built with `-fno-strict-aliasing` (spec §16.5), so the C compiler must assume a
store of an element may have overwritten `self->m_data` itself, and reads it again from
memory after every store. In `List`'s sort, reading `m_data` into a local before the loop
(`partition_branchless`, `network_sort`) was worth about as much as the sorting networks.
Every such loop, in `std` and in a program, pays it, and a program should not have to
write that local by hand.

**What Dazzle knows that C does not.** Not that a `&mut` is the only way to its memory:
it is not, since §6.7 keeps aliasing (`&mut xs[i]` beside `&xs[j]`), so `restrict` on a
`&mut` parameter would be wrong for safe code and is not this task. What holds is
ownership: what an `own ^mut T` holds belongs to its owner alone, so a list's block never
contains the list, and no store into the block can change the list's fields. A store to
`data[k]` through the field cannot change the field.

**How to use it.** Not by excluding functions that use `unsafe`: every element access in a
`std` container is `unsafe`, the sort's included, so that would exclude exactly the case
that showed this. In the C `dz_c` emits, keep an `own` pointer field read once in a local,
and read it again only after something that can change it: a write to the field or to the
struct that holds it, a move or drop of that struct, or a call that is not inlined and can
reach the struct (with LTO, the sort's comparison was inlined, so only the stores were
left).

**For the user to settle before building:** that "an `own` pointer never points at or into
its owner" is a rule `unsafe` code must keep (§1.1, §5.2), written into the spec with a
§21 row. Code that breaks it would already free its owner from under itself, so it is
likely true of every program now, but the optimisation makes it a promise.

**What it is worth, measured on 2026-12-29.** The C was built with `-fstrict-aliasing`, for the measurement alone, which lets clang assume a number written into a list
changes neither its address nor its length: most of what this task would let it assume, but for lists of bytes and of pointers. `ecs` took 0.137 s against 0.142, and of LangArena's
49 tasks all but two were within 6% either way, most within 2%. The two gained more: `Sort::Merge` (0.90) and `Compress::HuffDecode` (0.84), and the second moves as much between builds that
change nothing in it. So there is little here to pay for a new promise in the language; where a loop in `std` needs it, reading the address once does it (T-1542).

Done when:

- `partition_branchless` and `network_sort` lose their hand-written `let data = m_data`
  and keep their speed (sortbench, clang and gcc, as T-0487's table measured);
- the benchmark programs are measured before and after (`tools/bench_programs.py`), to
  see what it gains beyond the sort;
- the sanitizer and run corpora pass.

## Where the code is

| What | Where |
|---|---|
| The hand-written locals it replaces | `crates/dz_project/src/std/collections/list.dz` (`partition_branchless`, `network_sort`) |
| The lowering a field read goes through | `crates/dz_c/src/lower.rs`, `crates/dz_c/src/ir.rs` (`Expr::field`) |
| Why the C reloads | spec §16.5 (`-fno-strict-aliasing`); `docs/spec/06-value-semantics-ownership-copy.md` §6.7 "What stays allowed" |
| The measurement | T-0487's task file (sortbench, frame times) |
