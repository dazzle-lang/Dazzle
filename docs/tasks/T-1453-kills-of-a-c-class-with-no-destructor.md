---
id: T-1453
title: A function that calls a method of a C++ class with no destructor need not say `kills`
milestone: M22
status: open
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

`g.grow()` in place of `grows(&mut g)` is refused. Asking every function that calls a non-`const` method of any C++ class for `kills` would close it; what it costs right programs is to be measured
on the bindings, where classes of plain numbers have such methods.

## Where the code is

| What | Where |
|---|---|
| what has to be said | `crates/dz_flow/src/steps/ties/own.rs`: `allowed`, by `Slots::must_say` |
| a class of C++'s | `crates/dz_flow/src/steps/ties/place.rs`: `is_a_class` |
| what the first check asks | `crates/dz_flow/src/ties/access.rs`, by `cpp_owned` |
