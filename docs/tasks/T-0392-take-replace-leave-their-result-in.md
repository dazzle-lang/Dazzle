---
id: T-0392
title: take and replace leave their result in the block's region
milestone: M22
status: open
kind: bug
area: ownership
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** A use-after-free in safe code, from placement:

```dz
fn main() {
    let mut names = List<String>()
    {
        let mut tmp = String::from("a string long enough for the heap")
        names.push(take(&mut tmp))
    }
    println!("{}", names[0])     // ASan heap-use-after-free; gcc and release segfault
}
```

The same with `replace(&mut tmp, …)`, `take` on a `Box`'s value, and on a union payload
bound by `case Named(&mut n)`. `DZ_REGIONS=0` is fine. A program's own
`fn mine(x: &mut String) -> String in x@home` doing the same is placed right ("taken out
by `mine` and moved on"), and so are `pop`, `remove` and the other container methods, but
std's free functions `take` and `replace` are not followed.

**The fix.** In placement, a call to any function whose result is `in x@home` gets the
"taken out by … and moved on" treatment from its signature, not from its body.

## Where the code is

| What | Where |
|---|---|
| Placement of a result taken out of a place | `crates/dz_flow/src/placement.rs` |
| `take`, `replace` | `crates/dz_project/src/std/` |

**Done when** the four forms run clean with regions on, and `tests/run/hazards_region_homes` has them.
