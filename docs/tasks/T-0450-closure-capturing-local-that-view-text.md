---
id: T-0450
title: "A closure capturing a local that is a view: text a C error, a reference to a struct a crash"
milestone: M12
status: done
kind: bug
area: codegen
---

**Done 2026-12-06**, found by the roguelike (T-0138, "Steering by maps"). A closure's
captures are passed to its C function as an array of addresses (§7.8), each `(void*)` of
the capture's value. Two kinds of local went wrong:

- **A `&str` or a slice**, which C holds by value (`dz_str`): the array held `(void*)name`,
  a struct cast to a pointer, which no C compiler takes ("cannot convert to a pointer
  type"). The game's autopilot captured a quest's name, `f.name.as_str()`.
- **A local that is itself a reference to a struct**, `let first = &units[0]`: the closure
  reads its capture as `Unit**`, the address of the local, but `&first` lowers to `first`
  alone (a reference to a reference is the reference, as `&mut xs[i]` is), so the array held
  the `Unit*` and the closure read the struct's first bytes as a pointer: a crash on the
  first call, in `storm_centre`, through `filter`.

```dz
fn count_if<T>(xs: &List<T>, keep: view fn(&T) -> bool) -> i32 { … }

let word = prefix.as_str()
name_all(1, fn(i) { return format!("{}-{}", word, i) })        // C error
let first = &squad[0]
count_if(&squad, fn(u) { return u.hp > first.hp })              // crash
```

Now a capture of a value C holds by value is a copy in a local beside the array, which the
closure reads through its address; and a capture of a reference local stores the local's
address. A capture of a text local the closure assigns would write the copy: nothing
writes one yet, and a closure kills nothing it captured (§7.8).

## Where the code is

| What | Where |
|---|---|
| The array of captures, built where the closure is made | `crates/dz_c/src/lower.rs`, `closure` |
| Each capture read in the closure's C function | `lower.rs`, the parameter loop of `lower` (`i < body.captures`) |
| The test: both captures | `tests/run/closures/` |
