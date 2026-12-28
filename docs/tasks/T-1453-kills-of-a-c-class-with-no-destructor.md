---
id: T-1453
title: A function that calls a method of a C++ class with no destructor need not say `kills`
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-28
---

Found 2026-12-28 while the second check of references was taught C++ (T-1452). A class with a destructor owns memory, and a function that calls a non-`const` method of
one says `kills` (`DZ0415`). A class that owns some through a raw pointer, and has no destructor, is not asked for it, so its caller is not told:

```dz
// struct Plain { int *p; int &at(); void grow(); };   grow frees p and allocates another
fn grows(g: &mut c::Plain) { g.grow() }

fn main() {
    let mut g = c::Plain{}
    let r = g.at()
    grows(&mut g)
    println!("{}", r)       // reads freed memory
}
```

`g.grow()` in place of `grows(&mut g)` is refused.

**Done 2026-12-28 (r514).** The import says which classes have a pointer or a reference in them, private members and bases included (`Layout::points_out`), and those are treated as one with a destructor is.
A class of numbers alone is not, and nothing is said of it. Over 454 projects, the examples and the eight bindings among them, no program is newly refused.

## Where the code is

| What | Where |
|---|---|
| what has to be said | `crates/dz_flow/src/steps/ties/own.rs`: `allowed`, by `Types::must_say` |
| which classes point out | `crates/dz_cppimport/src/clang/records.rs`: `points_out` |
| a class of C++'s | `crates/dz_flow/src/steps/ties/slots.rs` and `place.rs`: `is_a_class` |
| what the first check asks | `crates/dz_flow/src/ties/access.rs`, by `cpp_owned` |
