---
id: T-0374
title: A C++ operator[] that reallocates is IndexMut, which kills nothing
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs the user's call** before it is built: see the options. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** A non-`const` C++ `operator[]` is imported as `IndexMut`, which kills
nothing, but C++'s may grow the object (`std::map`'s inserts, and any `Grower` like this):

```cpp
class Grower { public: Grower(); ~Grower(); int& operator[](int i); /* grows when i >= n */ private: int* data; int n; };
```

```dz
let mut g = hz::Grower()
let r = &mut g[0]
g[100] = 1      // reallocates
r = 5           // ASan: heap-use-after-free WRITE; gcc writes into freed memory silently
```

`crates/dz_check/src/lib.rs` (`f.kills_unknown = f.is_mut && op != Operator::IndexMut`)
exempts it on purpose, so `v[i] = x` on an imported class keeps other views alive.

**The options.**

1. *A non-`const` `operator[]` is a method that may kill `self`* unless the recipe vouches
   it does not (a key beside `keeps`, `index_keeps = ["hz::Grower"]` or similar); vouched,
   it is `IndexMut` as today.
2. *Always a method that may kill*: `g[i]` still works, but a view into `g` dies at every
   indexing write, which makes C++ vectors of their own awkward.
3. *Leave it, and say so in §15.2*: the recipe's `keeps = []` already vouches, and a
   growing `operator[]` is the library's to declare.

Recommended: 1. Making `IndexMut` itself kill `self` would make every Dazzle `List`'s
`xs[i] = v` kill its views, which is wrong for Dazzle types.

## Where the code is

| What | Where |
|---|---|
| Where IndexMut is exempted | `crates/dz_check/src/lib.rs`, `collect_foreign`, the operator arm (`kills_unknown`) |
| What a recipe vouches | `crates/dz_project/src/lib.rs`, `keeps`, `thread_safe` |

**Done when** the user has chosen, the probe above is refused (DZ0413) unless the recipe vouches, and a vouched class still lets `v[i] = x` keep other views.
