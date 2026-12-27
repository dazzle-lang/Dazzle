---
id: T-1443
title: Closures that write two fields of one value, run at the same time
milestone: M22
status: open
kind: design
area: flow
filed: 2026-12-27
---

For after 0.6. A closure is given to its call with all that it captured, and `p` is captured whole (§22.7), so this is `DZ0424` though nothing in it races, for a parameter, a local and `self` alike:

```dz
fn fields(p: &mut Point) lends p {
    let a = fn() { p.x += 1 }
    let b = fn() { p.y += 1 }
    parallel {
        a()
        b()
    }
}
```

Calls of a function are told apart by field, `parallel { add(&mut p.x)  add(&mut p.y) }`, and that is the way out in 0.6 (the owner's call, 2026-12-27).

**The question:** whether what a closure captures is the fields that its body names, as it is captured, or the whole value, as it is now. By fields, two closures of one value could run at once and the rule of §22.7 stays as it
is, each capture given to the call. It changes what a program means nowhere else, but a closure's captures are read off its body, so an edit of one line of it can make the block beside it a mistake.
