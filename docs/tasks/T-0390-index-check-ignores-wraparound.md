---
id: T-0390
title: The index check ignores wraparound
milestone: M5
status: done
kind: bug
area: ownership
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** A use-after-free in safe code, and a data race in `parallel` code by
the same rule:

```dz
fn main() {
    let mut names = List<String>()
    names.push(String::from("zero, a string long enough for the heap"))
    names.push(String::from("one, a string long enough for the heap"))
    let i: usize = 1
    let c = names[i + 18446744073709551615].as_str()     // names[0]
    names[i - 1].push_str("-grown-past-its-capacity-for-sure-by-a-lot-of-text-again")
    println!("{}", c)    // ASan heap-use-after-free
}
```

`Index::distinct` (`crates/dz_flow/src/ties.rs`) compares `Offset(l, a)` and `Offset(l, b)`
as `i128`, but index arithmetic wraps at the index type's width.

**The fix.** Compare the offsets modulo 2^width of the index's type (`usize`: 2^64), or
build an `Offset` in `index_key` (`ties/body.rs`) only for constants small enough that no
wrap can make two equal. The second is simpler and loses nothing a program writes.

## Where the code is

| What | Where |
|---|---|
| Two indices kept apart | `Index::distinct` in `crates/dz_flow/src/ties.rs`; `index_key` in `ties/body.rs` |

**Done when** the probe is refused (DZ0413), and so is the same pair as two `parallel` arguments.
