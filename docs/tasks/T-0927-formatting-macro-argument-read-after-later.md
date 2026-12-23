---
id: T-0927
title: A formatting macro's argument is read after a later argument changes it
milestone: M3
status: open
kind: bug
area: codegen
filed: 2026-12-23
---

Found 2026-12-23 with T-0773. §12.9 says a formatting macro evaluates its arguments as a call does,
left to right (§7.2). This prints `2 2`, not `1 2`:

```dz
fn inc(n: &mut i32) -> i32 {
    n += 1
    return n
}

fn main() {
    let mut n = 1
    println!("{} {}", n, inc(&mut n))
}
```

An argument that is a place is passed as a `&` to it, so what is written is what the place holds once
every argument has run. `xs.len()`, a value, is right.

Two cases to settle:

- **A number, a `bool`, a `char` or any other plain value**: a copy taken where the argument stands, only
  where a later argument may write it (`may_be_written`, T-0773).
- **A `String`, a list**: `println!("{} {}", name, name.pop() == none)` prints the shortened name. A copy
  costs an allocation, and written as a call, `f(&name, name.pop())`, it is a reference kept over a
  change to what it refers to, which ties judge. Whether the macro is refused the same way is a question
  for the language.

## Where the code is

| What | Where |
|---|---|
| a reference the statement alone uses | `ExprKind::Ref`, `temporary`, `crates/dz_hir/src/lib.rs` |
| whether a later argument may write a value | `Lower::may_be_written`, `crates/dz_c/src/lower.rs` |
