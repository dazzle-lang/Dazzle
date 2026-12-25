---
id: T-1267
title: A handle given to a method or a constructor is not known to be the one it keeps
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-25
---

**Safe code that reads freed memory, and that writes one value from two threads.** Found by asking what an iterator's `advance` may do to the list a
loop beside it walks:

```dz
struct Log {
    lines: Rc<List<String>>
    pub Log(lines: &Rc<List<String>>) { self.lines = lines.clone() }
    pub fn clear(&mut self) { if let &mut xs = lines { xs.clear() } }
}

let mut log = Log(&lines)
if let &xs = lines {
    let s = xs[0].as_str()
    log.clear()
    println!("{}", s)      // freed
}
```

`Births` (T-0543) works out where each `Rc` may have been made, so that writing through one ends no view through another that cannot
be the same. It had two holes, and each left a parameter with no birthplace at all, which meets nothing:

- a body's parameters have `self` first and a call's arguments do not have it, so each argument of a method or a constructor was given to the
  parameter before its own, and the last to nobody;
- a call of a type's own function, `Log::of(&lines)`, or of a base's method, `Base::keep(self, h)`, was not followed to the body it runs.

**Done** (2026-12-25). Arguments go to the parameters after `self`, and those calls are followed. The other ways a handle can reach
a field were tried and are seen: a base's constructor, an override, a trait, a default, `replace`, a closure, a method as a value, a loop, a generic holder.

Test: `tests/errors/handle_kept_by_a_method.dz`.

## Where the code is

| What | Where |
|---|---|
| which parameter an argument is | `first_given`, `Walk::call` in `crates/dz_flow/src/births.rs` |
| which body a call runs | `called` there |
