---
id: D-0272
title: Two elements of a program's own `Index` are never known apart
status: open
---

**Built the strict way, 2026-12-25 (T-1233), for the owner to settle.** §6.7 says that `xs[0]` and `xs[1]` are known apart, and did not
say for which `xs`. For an array, a `List` and a `Deque` it is a fact. For a type of the program's own, `r[i]` calls its
`Index`, which is safe code and may give one element for both:

```dz
fn index_mut(&mut self, i: usize, loc: SourceLocation = #location) -> &mut List<i32> in self.items@items {
    return &mut items[i % 2]
}

let a = &r[0][0]
r[2].clear()              // frees what `a` points into: accepted before
println!("{}", a)
```

**As it is built.** Two indices are known apart only for `std`'s containers. In a type of the program's own any `r[i]` may be any `r[j]`, so
`swap(&mut r[0], &mut r[1])` is refused (`DZ0413`) and is written on the list inside, `r.items`.

**The alternative** is a word on the `impl`, `unsafe` to write, by which a type promises that different indices give different elements.
It could be added later without changing any program, so the recommendation is to leave it until a program needs it.
