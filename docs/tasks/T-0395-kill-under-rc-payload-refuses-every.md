---
id: T-0395
title: A kill under an Rc's payload refuses every view into it
milestone: M5
status: open
kind: feature
area: ownership
---

**Needs no input.** Found 2026-12-05 by the language probe (not unsafe: it refuses good code).

```dz
if let &mut n = rc {
    n.name.push_str("x")
    println!("{} {}", n.name, n.hits)    // two DZ0413s, though `hits` was never freed
}
```

The same code through a `Box` or a plain `&mut` is accepted. The ties check seems to
collapse a kill under the shared `Rc<T>` place into the whole place. It should kill
`n.name`'s text only, as it does for a `Box`.

## Where the code is

| What | Where |
|---|---|
| Places under an `Rc` | `crates/dz_flow/src/ties.rs`, `crates/dz_flow/src/ties/body.rs` |

**Done when** the program above is accepted, and `tests/flow` has it beside a refused one
that reads `n.name`'s old view.
