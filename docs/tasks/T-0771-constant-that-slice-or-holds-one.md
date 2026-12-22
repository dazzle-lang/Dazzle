---
id: T-0771
title: A constant that is a slice, or holds one, checks clean and is wrong in the C
milestone: M3
status: done
kind: bug
area: codegen
---

Found 2026-12-21 with T-0769, and older than it. Two programs `dz check` accepts:

```dz
const K: [2]&[]i32 = [&[1, 2], &[3]]

fn main() {
    println!("{}", K[0][1])     // prints 32759, or anything
}
```

```dz
const R: &[]i32 = &[1, 2, 3]

fn main() {
    let r = R                    // the C does not compile: `invalid initializer`
    println!("{}", r[2])
}
```

The first is safe code reading memory that is gone (spec §1.1): the constant is a function in
the C, and its slices view arrays local to it. The second gives the constant's function the
type of the array's address and its reader the slice's. The same holds for a constant `view
struct` with a slice in it.

**A default was the same.** `pub rows: &[]i32 = &[7, 8]` in a `view struct` printed `0`, and a
parameter's `xs: &[]i32 = &[1, 2]` did not compile in C. `const Q: &P = &P{ x: 3 }`,
a reference to a value that is no array, handed back a local's address too.

**What was done (r309).** What a constant or a default views is made a constant of its own
where it is written with constants (`dz_check::lift`), and a view of anything else that it
hands back is `DZ0553`. A constant declared in a type keeps §7.3's narrower rule, so
`pub const R: &[]i32 = &[1, 2, 3]` is refused there.

## Where the code is

| What | Where |
|---|---|
| which constants are objects | `crates/dz_check/src/storage.rs`, `constant_object`, `of_constants` |
| a constant's initialiser | `crates/dz_c/src/lower.rs`, `constant_text`, `initializer` |
| a constant's C | `crates/dz_c/src/glue.rs`, `const_fn`, `built_once` |
| what a constant or a default views, lifted out | `crates/dz_check/src/lift.rs` |
| the refusal | `crates/dz_flow/src/ties/body.rs`, `dying_views`; `crates/dz_flow/src/lib.rs`, `report_dying_views` |
| a parameter's default as a function | `crates/dz_c/src/lower.rs`, `default_arg` |
