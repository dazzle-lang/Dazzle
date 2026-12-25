---
id: D-0271
title: "`sends` on a `virtual` method is a promise for its overrides"
status: decided
---

**The owner decided it, 2026-12-25**, on MO-Q1 of the audit of ownership and memory of 2026-12-24.

**The problem.** A base's method that keeps nothing, and an override that does:

```dz
struct Shelf {
    pub n: i32
    pub virtual fn keep(&mut self, s: String) kills self sends s to self {}
}

struct Bookcase : Shelf {
    pub books: List<String>
    pub override fn keep(&mut self, s: String) kills self sends s to self { books.push(s) }
}
```

A clause says exactly what a body sends (D-0097), so the base's was `DZ0422`, and an override may send no more than its base (`DZ0909`). Nothing could be
written but an abstract base.

**The rule.** `sends` on a `virtual fn` with a body is a promise for the overrides, as `kills` (D-0135) and `in self@home` (D-0170) are, and the body
is not held to it. An override is held to its own clause both ways, so one that sends nothing says nothing, as it may promise less
than its base.

**Why it is sound.** A call through the base, a `Box<Base>` or an `Rc<Base>` reads the base's clause and places `s` where it says, in the home of the value
behind the reference, whichever body runs. A body that does not keep `s` drops it, and memory placed in a longer-lived home than it needed
is freed there: the clause costs room, never safety. An override cannot keep what the clause leaves out (`DZ0909`, `DZ0421`).

**What it costs.** A caller of the base's own body places `s` further out than it needs to.
