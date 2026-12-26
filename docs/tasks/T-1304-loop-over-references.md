---
id: T-1304
title: A loop over references goes on after its body freed what they refer to
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Safe code, accepted, that reads freed memory (RV-11, RV-12 and RV-17 of the audit of references and views):

```dz
for x in [&l[0], &l[1]] { see(x)  grow(&mut l) }                   // the second pass reads what `grow` freed
for x in m.filter(fn(e) { return e > v[0] }) { grow(&mut l) }      // `v` is `l[..]`, and the closure runs again
for x in [&mut a, &mut b] { x.push(1) }  see(first_of_a)           // the push was taken for one into the array
for a, n in [(&l[0], 1), (&l[1], 2)] { grow(&mut l) }              // `a` is copied through the reference by each pass
```

So over a local array or a slice of it, a `List<&T>`, a `List<&[]T>`, a map's values, tuples and optionals of references, view structs in a list.

## Built

What a pass takes its names from is worked out as the pass begins, from what the elements hold then, where it was worked out once before the
loop: a kill in the body, or another reference put in an element, is seen. A name that copies a reference is what that refers to, in an array and a
slice as in a list. A pass reads what the iterator's closure reads, and what an iterator of the program refers to.

## Not done

`for &mut x in m.values_mut() { free(&mut l)  x = other[..] }`, where the map's slices are of `l`, is refused as before: `x` may still be of `l`.

A parameter that holds references in another type, `t: &[1]&mut List<i32>`, `t: &List<&mut List<i32>>` indexed, `t: (&mut List<i32>, i32)`, may be
grown through with no `kills`: that is T-1306, and not the loop's.

## Not run yet

`dz_flow`'s tests, `dz_driver`'s `errors`, clippy and the random programs, on this state.

## Where the code is

| What | Where |
|---|---|
| what a loop runs over | `StmtKind::For` in `crates/dz_flow/src/ties/body/stmts.rs`, `Walk` in `loops.rs` |
| each pass | `names_of_pass`, `pass_reads`, `steps_over_views`, `loop_body` in `crates/dz_flow/src/ties/body/loops.rs` |
| the tests | `tests/flow/loop_over_references.dz`, `tests/run/loop_over_references`, `over_references` in `tools/fuzz_mix.py` |
