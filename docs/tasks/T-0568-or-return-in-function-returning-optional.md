---
id: T-0568
title: `or return` in a function returning an optional writes a bare `return;` in C
milestone: none
status: open
kind: bug
area: codegen
---

Undefined behaviour in safe code, which spec §1.1 promises never happens. In a function whose
result is an optional, `or return` on an optional (or a `^T`) is lowered to `return;` with no
value, so the caller reads whatever the result's memory held. Spec §9.5 says the function
returns `none`.

```dz
fn half(n: i32) -> i32? {
    if n % 2 != 0 {
        return none
    }
    return n / 2
}

fn quarter(n: i32) -> i32? {
    let h = half(n) or return
    return half(h)
}

fn main() {
    println!("{}", quarter(3) == none)
    println!("{}", quarter(8) == none)
}
```

With `DZ_CC=gcc`, `dz run` prints gcc's warning, which also breaks invariant 7 (warning-clean C):

```text
main.dz:14:9: warning: 'return' with no value, in function returning non-void [-Wreturn-type]
```

It printed `true` here by luck; with a `(&str)?` result, `q(3) == none` printed `false`. The
warning also points at line 14, the call in `main`, where the `return` is on line 9.

Check every form: `or return` on a `T?`, on a `^T` and on a `!->` call, in a function returning
`U?`, a `(&T)?`, a value and nothing; and add a `tests/run/` program that prints each.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | where an `or` clause's `return` is lowered (not yet located) |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
