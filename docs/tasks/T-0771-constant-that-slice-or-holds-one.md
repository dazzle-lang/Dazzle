---
id: T-0771
title: A constant that is a slice, or holds one, checks clean and is wrong in the C
milestone: M3
status: open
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

**What it would take.** The array behind `&[…]` in a constant is an object of its own, as a
constant array of constants is since T-0769, and the slice points at it. Where its elements
are not constants (`&[f(), 2]`) nothing holds the array, so the constant is refused.

Done when both programs print the right number, `&[f(), 2]` in a constant is refused with a
code, and a case of each is in the corpora.

## Where the code is

| What | Where |
|---|---|
| which constants are objects | `crates/dz_check/src/storage.rs`, `constant_object`, `of_constants` |
| a constant's initialiser | `crates/dz_c/src/lower.rs`, `constant_text`, `initializer` |
| a constant's C | `crates/dz_c/src/glue.rs`, `const_fn`, `built_once` |
