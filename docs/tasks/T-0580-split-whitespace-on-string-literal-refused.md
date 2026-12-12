---
id: T-0580
title: `split_whitespace()` on a string literal is refused in a `for` loop
milestone: none
status: open
kind: bug
area: ownership
---

```dz
fn main() {
    let line = "  10 20 30  "
    for word in line.split_whitespace() {     // DZ0436
        println!("{}", word)
    }
}
```

is refused with `DZ0436`, "a loop's element, from a value whose views are not followed". The
same loop is accepted when `line` is a `String`, and `.split(" ")` and `.lines()` on the
literal are accepted.

| Where | |
|---|---|
| `crates/dz_flow/src/ties/` | how `split_whitespace`'s result is followed back to a static text |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
