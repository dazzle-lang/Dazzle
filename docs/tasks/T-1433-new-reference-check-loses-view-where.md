---
id: T-1433
title: The new reference check loses a view where two places no one names are of different types
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by asking the callers of `Iterable`'s defaults, while T-1404 was being done. Only the new check (T-1394) had it; today's refuses the program. With AddressSanitizer it is a heap-use-after-free.

```dz
fn main() {
    let mut s = String("a text long enough to live on the heap and not in place")
    let mut xs = List<&str>()
    xs.push(s.as_str())
    let mut it = xs.filter(fn(_) { return true })
    s = String("other")
    if it.valid() {
        println!("{}", it.get())
    }
}
```

A place that is somewhere under another, no one knows where, was one place whatever its type, and kept the type of whoever asked first. `filter` returns two views that are somewhere, the slice and the function, so
what the elements refer to was looked for among functions, and none was found. Such places are now one only if they are of one type (`Places::unnamed`, `crates/dz_flow/src/steps/ties/place.rs`; `Places::slots_somewhere`
is what reads all of them), and what is loaded was already every slot there that may be of the type. No corpus had the shape: `tests/steps/elements_end_under_an_iterator.dz` has it now. Over the five containers of `std`
and their four ways to an iterator, 20 programs that end the text first are refused, and the 20 that end it after are accepted.
