---
id: T-0395
title: A kill under an Rc's payload refuses every view into it
milestone: M5
status: done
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

## What was done (2026-12-10)

The value an `Rc`'s `if let` binds is the guard's `ptr()`, a call whose result says no `in`,
so the walk took it as anywhere in the guard (`Origin::anywhere`), and a kill made through
it, `n.name.push_str(…)`, as a kill of the whole shared place: `n.hits` was refused. It now
gets the place a `Box`'s value gets (D-0094 point 3): the shared root's `@value`, tied to its
storage, so a kill of one field ends views into that field's memory only. A write through
another `Rc<Unit>` in the same body still ends it, every `Rc<Unit>` being one place.
`tests/flow/rc_shared_value.dz` has the program above accepted, beside a view of
`n.name`'s text kept across the push, refused.

Found on the way, older than this fix: through a call, a function given `&mut Rc<Unit>` can
write the shared value while its caller views into it, and nothing is reported (T-0527).

## Where the code is

| What | Where |
|---|---|
| Places under an `Rc` | the `Guarded` arm of `expr` and `shared_root`, `crates/dz_flow/src/ties/body.rs` |

**Done when** the program above is accepted, and `tests/flow` has it beside a refused one
that reads `n.name`'s old view.
