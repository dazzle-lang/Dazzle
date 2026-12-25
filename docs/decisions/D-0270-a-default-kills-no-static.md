---
id: D-0270
title: A default kills no static
status: decided
---

**The owner decided it, 2026-12-25**, on MO-06 of the audit of ownership and memory of 2026-12-24.

**A default, a field's or a parameter's, may kill no static**, as a `drop` may not. It is refused where it
is written (`DZ0442`).

```dz
#[thread_local]
static NAMES: List<String> = List<String>()
fn next_id() -> i32 kills NAMES { NAMES.clear(); return 1 }

struct Unit { pub id: i32 = next_id() }     // error: a default kills `NAMES`
```

`let u = Unit{}` with a reference into `NAMES` was accepted, and read freed memory. A default is run by
`let x: T` in a generic function, by `resize`, by a literal that leaves the field out and by a call that
leaves the argument out, and no signature between them and the reader names it.

The alternative was to follow a default's kills to every place its value is made. A generic's `let x: T`
runs the default of a type it does not know, so it would have to be taken to kill what any default in the
program kills, and an error would appear in one function for a default written in another.

**What follows from it**, where the question did not say:

- **A union's payload default** is a field's.
- **A constructor that can be called with no arguments** is its type's default (§6.2): `let x: T`, a field with
  no `= …` and `resize` run it as they run a field's. So it kills no static either, its clause included. One that
  takes an argument may, as its callers name it: `Named(String("a"))`.
- **A static that owns nothing is written still**, `LAST += 1`: that kills nothing.

Built 2026-12-25 (T-1222).
