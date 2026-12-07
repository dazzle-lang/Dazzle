---
id: T-0461
title: A method's result through a view struct built by a literal outlives a kill
milestone: M12
status: done
kind: bug
area: ownership
---

**Needs no input.** Found 2026-12-07 while probing T-0460. Safe code writes freed memory:

```dz
view struct Guard {
    pub m_list: &mut List<i32>
    pub fn first(&mut self) -> &mut i32 {
        return m_list.get_mut(0) or unreachable
    }
}

fn main() {
    let mut xs = List<i32>()
    xs.push(5)
    let mut g = Guard{ m_list: &mut xs }
    let e = g.first()                 // in `xs@items`
    for i in 0..1000 {
        g.m_list.push(i)              // moves the array
    }
    e = 77                            // accepted: should be DZ0413
}
```

`DZ_REGIONS=0` with `-fsanitize=address` reports a heap-use-after-free at `e = 77`. With
regions, the list sits at the top of `main`'s arena and grows in place, so the bug stays
hidden there, but only by luck.

**Why.** A view struct built by a literal views exactly what its fields were given:
`Origin::at(xs)`, not broad. A method's result with no `in` is "in what the struct views"
(§6.7), and it takes that origin as it is, still exact. But the method may return anything
under `xs`. Built by the constructor `Guard(&mut xs)`, the struct's view is broad, and the
same program is refused, as it should be.

**A second form: through a declared tie.** The same with the clause written out, `tie @list =
m_list` and `pub fn first(&mut self) -> &mut i32 in self@list`, returning `m_list.get_mut(0)`,
is accepted too, and ASan reports the same use-after-free. The body check takes an element
of the list as "in `self@list`". The caller takes a result in `self@list` as at the list
itself, which a push into it does not end. One of the two has to give. A tie on a reference
field names exactly what the field refers to, so the body check should refuse anything that
field's referent owns behind a pointer: an element is `in self@items`, with `tie @items =
m_list@items`. T-0460's design builds on that reading, so settle it there first.

**The fix.** A result elided to a view struct, or `in` it whole, is broad over what the
struct views, as a result elided to any other input is (§6.7, T-0324). A field read
straight off the struct, `g.m_list`, stays exact, which is what `Guard{…}` with
`g.m_list.push(1)` relies on. Add the program above to `tests/flow/` with its valid twin.

**Done 2026-12-07: the first form.** `invoke` broadens what a view struct views wherever a
result stands for the struct whole: the elided or `in self` result, and the address
dependency `result_roots` adds. `tests/flow/view_struct_literal_result.dz` has the program
above (DZ0413) and its valid twin, a push through the field. **The second form is T-0460's**: its rule 1 holds a body's
`in` to the place's own bytes, so `-> &mut i32 in self@list` returning an element is
`DZ0414` there.

## Where the code is

| What | Where |
|---|---|
| A broad view | `crates/dz_flow/src/ties/body.rs`, `Origin::broad`, `Origin::anywhere` |
| What a view struct given to a call stands for | `crates/dz_flow/src/ties/body.rs`, the function documented "What an origin denoting a view struct itself stands for, as a result's input" (about line 2413) |
