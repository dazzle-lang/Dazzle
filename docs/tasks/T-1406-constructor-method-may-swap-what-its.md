---
id: T-1406
title: A constructor's method may swap what its ties view, and its into clauses are believed
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. A constructor says with `into @a` which argument fills which tie, and is held to it field by field. The method it calls last swaps the two views, which needs no
clause, and the constructor is not asked again. The caller keeps the text of `y` as if it were that of `x`: AddressSanitizer says heap-use-after-free. Called after the struct is made,
the same method is `DZ0413` at the caller, since what it views may be either's from then on.

**For the user to decide.** The new checker cannot tell this from `std`'s own `Split`, whose constructor calls `self.find_end()`, which moves nothing: a signature does not say. So it refuses
a constructor that calls a `&mut self` method while it holds two views of one type by two ties. A method that moves what one tie views to another could have to say so, as one that sends to a
`&mut` in the struct does today (`sends self@b to self@a`, §6.7): then `swap` is refused where it is written, and `Split` is accepted. It is a new refusal, of a method that says nothing.

```dz
view struct Pair {
    m_a: &str
    m_b: &str
    tie @a = m_a
    tie @b = m_b
    pub Pair(a: &str into @a, b: &str into @b) {
        m_a = a
        m_b = b
        self.swap()
    }
    fn swap(&mut self) {
        let t = m_a
        m_a = m_b
        m_b = t
    }
    pub fn first(&self) -> &str in self@a { return m_a }
}
fn text(n: i32) -> String { return format!("text number {}, long enough to be on the heap", n) }
fn main() {
    let x = text(1)
    let mut r: &str = ""
    {
        let y = text(2)
        r = Pair(x.as_str(), y.as_str()).first()
    }
    println!("{}", r)
}
```

The new checker has the rule: what one tie of a view struct views is under that tie until a `sends` says otherwise, so `swap` is `DZ0421` where it is written, and a caller, a constructor too, takes a method that
says nothing to leave each tie as it was (`Walk::are_two_ties`, `crates/dz_flow/src/steps/ties/clauses.rs`, asked by both sides). `sends self@b to self@a` says it, and so does `kills self`, which ends the whole value and gives
another back, as `tests/run/results_through_ties` has it. `Split` is accepted. Tests: `tests/steps/constructor_calls_what_swaps_its_ties.dz`, `one_tie_sent_to_another.dz`, `two_ties_moved_by_other_ways.dz`.

It refuses programs that were valid. The owner settled it on 2026-12-27: `sends` was always meant to be asked there. The spec's side, r510 and §6.7, is written apart from this, on `rel-wire`.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/constructor_swaps_its_ties.dz`.
