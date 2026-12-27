---
id: T-1389
title: `let mut at = self`, to walk from `self`, is told to clone it
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. In a method, `self` is the value (§7.3), so `let mut at = self` in a walk that then writes `at = next` is a copy of the whole node. The errors go one at a time, `&at` at the `return`, then `dz fix`'s
`self.clone()`, then `DZ0507` once it is `&self`, which at last says what is wanted: `let mut at: (&Node)? = …`. Where a local made from `self` is later assigned a `&` of its type, the first error should say that.

```dz
struct Node {
    pub name: String
    pub children: List<Box<Node>> = List<Box<Node>>()

    pub fn child(&self, name: &str) -> (&Node)? in self@* {
        for &c in children {
            if let &n = c {
                if n.name.as_str() == name {
                    return n
                }
            }
        }
        return none
    }

    pub fn find(&self, path: &str) -> (&Node)? in self@* {
        let mut at = self
        for part in path.split("/") {
            let next = at.child(part) or return none
            at = next
        }
        return at
    }
}

fn main() {
    println!("{}", Node{ name: String("a") }.find("b") == none)
}
```

Done: `at = next` is where it is said, once, with the `let` it comes from and the one to write.

## Where the code is

| What | Where |
|---|---|
| the error | `crates/dz_check/src/check/places.rs`: `walks_from_self` |
| the test | `tests/errors/walk_from_self_by_value.dz` |
