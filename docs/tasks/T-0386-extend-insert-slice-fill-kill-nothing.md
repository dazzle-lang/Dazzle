---
id: T-0386
title: extend, insert_slice and fill kill nothing by their signature
milestone: M12
status: done
kind: bug
area: ownership
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** A use-after-free in safe code:

```dz
fn main() {
    let mut xs = List<i32>()
    xs.push(1)
    let k = &xs[0]
    xs.extend([2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20])
    println!("{}", k)    // ASan heap-use-after-free; gcc prints a stale 1
}
```

`xs.extend(xs.as_slice())` frees what it copies from, and `fill` on a `List<String>` frees a
viewed element's text. The `Extend<T>` trait (`std/collections/extend.dz`) declares
`extend`, `insert_slice` and `fill` with no `kills`, and std's bodies are trusted, so the
body's `reserve` is never held against the clause (a user's impl would get DZ0415).

**The fix.** `kills self@items` on `extend` and `insert_slice`, `kills self` on `fill`, in
the trait and its impls; `xs.extend(xs.as_slice())` is then DZ0420. And a test that runs
the ties check over std's own bodies, so a clause that says less than its body is caught
there too, which may find more.

## Where the code is

| What | Where |
|---|---|
| The trait and its impls | `crates/dz_project/src/std/collections/extend.dz`, `list.dz` |
| Where std bodies are trusted | `crates/dz_flow/src/ties.rs` (how `std` is skipped) |

**Done when** the probe and the self-extend are refused, and std's bodies pass the ties check in a test.
