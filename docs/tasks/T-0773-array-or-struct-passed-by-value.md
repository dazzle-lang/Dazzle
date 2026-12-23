---
id: T-0773
title: An array or a struct passed by value is read after a later argument changes it
milestone: M3
status: done
kind: bug
area: codegen
filed: 2026-12-22
---

Found 2026-12-22 with T-0769. Arguments are evaluated left to right, each completely before the
next (spec §7.2), and this prints 101, not 2:

```dz
fn by_value(xs: [2]i32, n: i32) -> i32 { return xs[0] + n }

fn bump(xs: &mut [2]i32) -> i32 {
    xs[0] = 100
    return 1
}

fn main() {
    let mut m = [1, 2]
    println!("{}", by_value(m, bump(&mut m)))
}
```

A number or a pointer read before a later call is held in a local; an array or a struct is
not, so the C reads it after the call has run. A copy of every such argument would cost more
than it must: only one a later argument may write needs it.

Done when it prints 2, a struct's case does too, and both are in `tests/run`.

**Done 2026-12-23.** `Lower::may_be_written` asks it: something in the body has a `&mut` to the local
(or a `&mut self` method is called on it), and a later argument has a call that can write. Such a value
is held in a local first; any other is read where it is, so most calls keep their C. A place reached
through a reference, or `self`, is its caller's, so any of the program's functions called later counts.
Held by `tests/run/argument_order`. A struct, tuple or array literal was already right.

## Where the code is

| What | Where |
|---|---|
| which earlier arguments are held | `crates/dz_c/src/lower.rs`, `args_as_listed`, `may_be_written`, `has_writer` |
