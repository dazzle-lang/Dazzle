---
id: T-0447
title: dz fmt put a multi-line closure in a for or while head at column 0
milestone: M12
status: done
kind: bug
area: tooling
---

**Done 2026-12-06**, found by the roguelike (T-0138, "Steering by maps"). A closure of more
than one statement in a `for` loop's head, or a `while`'s condition, was printed with its
body and closing brace at column 0:

```dz
fn main() {
    let xs = List<i32>()
    for x in xs.filter(fn(x) {
    let y = x
    return y > 1
}) {
        println!("{}", x)
    }
}
```

A `let` of the same closure was right: its statement is written with `emit_multiline`,
which indents every line of the rendered text, where the loop heads were written with
`line`, which indents only the first. Both heads use `emit_multiline` now.

## Where the code is

| What | Where |
|---|---|
| The `for` and `while` heads | `crates/dz_fmt/src/lib.rs`, `StmtKind::For` and `StmtKind::While` in the statement printer |
| A closure rendered as text | `lib.rs`, `ExprKind::Closure`, through `render_block` |
| The test | `tests/fmt/expressions.dz`, `fn closures` |
