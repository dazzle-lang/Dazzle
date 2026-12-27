---
id: T-1400
title: A `find` that calls itself is told `in self`, and `in self@*` is what works
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-27
---

Found by a critical review of the compiler, and still so at r503. The method below is `DZ0414`: what it returns points into `self.kids@items`, and the signature says `in self`. The help says that a reference must point where its `in` says, and not what to write. `in self@*` is accepted and is what a
walk down a tree needs (§6.7); the help should name it, and `dz fix` offer it.

```dz
struct Node {
    pub id: i32
    pub kids: List<Node>

    fn find(&mut self, id: i32) -> (&mut Node)? in self {
        if self.id == id { return &mut self }
        for &mut k in &mut self.kids {
            if let x = k.find(id) { return x }
        }
        return none
    }
}

fn main() { }
```

## Done (2026-12-27)

The help says `write in self@*`, wherever what is returned is under the place its `in` names. `dz fix` does not offer it: `in
self.kids@items` is right for a function that does not call itself, and says more to a caller.

## Where the code is

- `crates/dz_flow/src/ties/report.rs`: `RETURN_OUTSIDE_TIE`
