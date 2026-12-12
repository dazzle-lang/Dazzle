---
id: T-0581
title: An array of `String`s is refused where a `&[]String` is wanted
milestone: none
status: open
kind: bug
area: checker
---

```dz
fn count(xs: &[]String) -> usize {
    return xs.len()
}

fn count_t<T>(xs: &[]T) -> usize {
    return xs.len()
}

fn main() {
    let names = [String("ada"), String("bo")]
    println!("{}", count(&names))      // DZ0402: `[2]String` cannot be moved out of a reference
    println!("{}", count_t(&names))    // DZ0534: cannot infer `T`
}
```

The same calls with an array of `i32` or `f64` are accepted. Spec §5.3: `&[N]T` becomes `&[]T`.

| Where | |
|---|---|
| `crates/dz_check/` | the array-to-slice conversion for a type that is not plain data, and inference through it |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
