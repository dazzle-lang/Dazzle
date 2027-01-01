---
id: T-1621
title: dz check never ends on a view type that asks for a deeper one of itself
milestone: none
status: done
kind: bug
area: checker
filed: 2027-01-01
---

A type whose function makes the same type around itself has no end, which is `DZ0536` in 0.2 s (spec §8.4) for a plain struct. Where its fields and functions are made of what the
type parameter has, `I::Item`, the answer never comes: stopped after 25 s, in the compiler of 2027-01-01 before T-1385 and the one after it. Found while building T-1385, where `std`'s own adaptors had the
shape until they were made otherwise.

The cause is not pinned down. What was seen: the work doubles with each level, since `Kept<Kept<I>>::Item` is asked of `Kept<I>` more than once, and 32 levels are made before `DZ0536` says so.
Likely `copyable` and `project` in `crates/dz_check`, and what is kept of their answers.

The program, which is to give `DZ0536` as quickly as the plain one:

```dz
view struct Kept<view I: Iterate + Clone> {
    m_it:   I
    m_keep: view fn(I::Item) -> bool

    pub Kept(it: I, keep: view fn(I::Item) -> bool) {
        m_it = it
        m_keep = keep
        self.skip()
    }

    fn skip(&mut self) {
        while m_it.valid() && !m_keep(m_it.get()) {
            m_it.advance()
        }
    }

    /// The same again over this one, so each type asks for a deeper one.
    pub fn kept(&self, keep: view fn(I::Item) -> bool) -> Kept<Kept<I>> in (self@*, keep) {
        return Kept<Kept<I>>(self.clone(), keep)
    }
}

impl<view I: Iterate + Clone> Iterate for Kept<I> {
    type Item = I::Item

    fn valid(&self) -> bool {
        return m_it.valid()
    }

    fn get(&mut self) -> I::Item in self@* {
        return m_it.get()
    }

    fn advance(&mut self) {
        m_it.advance()
        self.skip()
    }
}

on start() {
    let xs = List<i32>([1, 2, 3, 4])
    let k = Kept<SliceIter<i32>>(xs.iter(), fn(x) { return x > 1 })
    for &x in k.kept(fn(x) { return x < 4 }) {
        println!("{}", x)
    }
}
```

It matters in the editor, whose server checks at each key.

## Done (2027-01-01)

**What was asked again is `I::Item`**: `TypeTable::project` worked out what the implementation chose each time it was asked. An iterator over another asks for the inner one's `Item` in its fields and in what it chooses itself, so each level asked the one below twice, and a
type nested 32 deep never had its answer. What is found is kept now, by the trait and what it is of, for as long as the table is.

Not kept: where two types that compare equal are not the same, which are function types that differ in what they end and the parameters of two bodies (`ty::is_told_apart`), and while it is being worked out whether a type can be copied, which takes what it is still finding
out to be so. The program above is refused with `DZ0536` in a second by a debug compiler, and in no time by a release one. Checks take the same time as before (three programs, 15 runs of each, alternately).

| What | Where |
|---|---|
| what a projection stands for, kept | `project`, `may_keep`, `chosen` in `crates/dz_check/src/lib.rs`, `Projected` in `sigs.rs` |
| which types may be looked up | `is_told_apart`, `crates/dz_hir/src/ty.rs` |
| the test, which never ended before | `tests/errors/view_type_deeper_each_time.dz` |
