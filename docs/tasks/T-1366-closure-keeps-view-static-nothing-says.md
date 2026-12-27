---
id: T-1366
title: a closure keeps a view of a static, and nothing says so
milestone: M22
status: done
kind: bug
area: flow
---

Found with T-0888.

```dz
let mut t: &str = ""
run(fn() { t = NAMES[0].as_str() })
NAMES.clear()
println!("{}", t)
```

A body that stores a view in what it was lent or captured is held to a `sends` that says it (`DZ0421`), where the view is of a
parameter, of a local, or of what the caller shows it. Of a static it was held to nothing, and a pair written for one was refused as
one that never happens (`DZ0422`). The caller then cleared the static and read the view.

## The family

Not closures alone: a function, a method, a trait's method, a function called by its value, and a constructor did the
same (`tools/fuzz_closures.py`, family `view`).

## What was done (r502)

- **`sends NAMES to t`** is the clause for it, and `DZ0421` asks for it. A caller's `t` is then of `NAMES`, and a use after `NAMES` is
  cleared is `DZ0413`. A trait's method, a function's type and an override are held to it by the rules there were.
- **A closure has no clause**, so it may not keep one: `DZ0421`, which says to keep a copy, or to take the view where the closure
  is called.
- **A constructor** that keeps one is `DZ0414`, since a struct's tie is an argument.
- Only a static that owns memory: nothing frees another, and a view of it is good for as long as the program runs.

**A default that hands back such a view** is the same hole with no function written at all: `text: &str = NAMES[0].as_str()` as a
field's default or a parameter's. Who leaves it out is told nothing. §5.3 already said that a default may only view what is built from
constants, and nothing asked it of a static: it is `DZ0553` (`tests/errors/default_views_a_static.dz`).

## Where the code is

| What | Where |
|---|---|
| a view stored in what was lent or captured | `crates/dz_flow/src/ties/body/views.rs`, `hold` |
| what a call's `sends` leaves in the caller | `crates/dz_flow/src/ties/body/parallel.rs`, `hold_sent` |
| what a constructor keeps | `crates/dz_flow/src/ties/body/regions.rs`, `keep` |
| the messages | `crates/dz_flow/src/ties/report.rs`, `report_static_sent` |
| the tests | `tests/errors/view_of_a_static_sent.dz`, `tools/fuzz_closures.py` |
| a default that views a static | `ties/body.rs`, `default_views` and `param_default`; `crates/dz_flow/src/lib.rs`, `report_default_views` |
