---
id: T-0927
title: A formatting macro's argument is read after a later argument changes it
milestone: M3
status: done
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

## Done (2026-12-23)

- **Plain data**, a number, a `bool`, a struct of them or a `&str`: copied where it stands, only where a
  later argument may write it (`copy_formatted`, with T-0773's `may_be_written`).
- **A `String`, a list**: given as a reference, so `println!("{} {}", name, name.pop() or …)` writes the
  shortened name, as `f(&name, name.pop() or …)` reads it. §12.9 says the arguments are evaluated as a
  call's are, and this is what a call given the same does; the section now says it.

Test: `tests/run/format_argument_order`.

## Where the code is

| What | Where |
|---|---|
| a reference the statement alone uses | `ExprKind::Ref`, `temporary`, `crates/dz_hir/src/lib.rs` |
| the copies | `Lower::copy_formatted`, `crates/dz_c/src/lower.rs` |
| whether a later argument may write a value | `Lower::may_be_written`, `crates/dz_c/src/lower.rs` |
