---
id: T-1068
title: A value taken out of an array's element, put in an array and consumed by a `for`, keeps its region
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-24
---

**Safe code reaches freed memory.** Found by `tools/fuzz_mix.py` (seeds 5016, 5198 and 5243) while the
Cranelift backend was compared with C (T-0343): both backends crash, so it is where the memory goes,
not either backend.

```dazzle
static SHELF: Mutex<List<String>> = Mutex<List<String>>(List<String>())

fn shelve(a: String) {
    let mut held = SHELF.lock()
    held.get_mut().push(a)
}

fn mk(n: i32) -> String {
    return format!("the text of number {}, long enough for the heap", n)
}

fn one() {
    let mut pair: [2]String = [mk(8), mk(9)]
    let v: [1]String = [take(&mut pair[1])]
    for e in v {
        shelve(e)
    }
}

fn main() {
    for i in 0..4 {
        one()
    }
    let mut held = SHELF.lock()
    for &s in held.get_mut() {
        println!("{}", s)
    }
}
```

`dz placements` puts both `mk`s of `pair` in `one`'s region, and the one `take` gives leaves with `v`'s
element. With `replace` for `take` it is the same. Handed to `shelve` directly, or through a `let`, both
go to the heap as they should ("passed to `shelve`"), and so does a plain local in place of `pair[1]`
("taken out by `replace` and moved on"). What is missed is the element of an array that is taken out
of into an **array literal** a `for` consumes.

**Why**: a `for` over an array moves each element into its binding, and the walk that follows regions gave
the binding a value with none. So the check that refuses a region had nothing to refuse at `shelve(e)`.
Placement itself relies on that check here, since the text comes out by `take`. The same for a tuple's
parts, `for e, n in v`, a field of the element, `e.text`, an array of arrays, and an element assigned to a
local around the loop. A list or a map is not walked by value, and an iterator that gives away what it
owns would have to say `kills`, which `Iterate` does not, so an array is the one thing this could happen to.

**Fixed**: a binding that owns memory is in every region, or home, the array's elements are.

Tests: `tests/run/array_for_moves_on`, a road to a case. Seeds 5016 and 5198 come from the same shape and
run right with 5243 (`python tools/fuzz_mix.py --seed 5016`).

**Measured**: `dz placements` of the 341 programs in `examples`, `tests/run` and `tests/bench_programs` puts
everything where it did, so their C, time and peak are the same. One is refused now, `consumed_tuples`,
whose `given` returns elements of its array and did not say so.

**Where the code is**

| What | Where |
|---|---|
| A `for`'s bindings in the region walk | `crates/dz_flow/src/ties/body.rs`, `hir::StmtKind::For`, `taken` |
| Where an allocation goes, and why | `crates/dz_flow/src/placement.rs` |
