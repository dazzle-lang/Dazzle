---
id: T-0392
title: take and replace leave their result in the block's region
milestone: M22
status: done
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

**Done 2026-12-07.** `built_and_left` asks every call's signature, through `taken_args`: an
argument lent by reference whose parameter the result is `in` the home of, with the result
moved on, takes the local it reaches with it, `std`'s functions as well as the program's.
`lent_root` follows the place through fields and through the references `if let &mut v = b`
(the `Box`'s guarded handle), `case Name(&mut n)` and `let r = &mut x` bind, so the four forms
go to the heap, "taken out by `take` and moved on". Two more forms of the same bug turned up
and are fixed with them: an element of a container, `take(&mut xs[0])` and `take(&mut s)` under
`for &mut s in xs`, which `lets_go` now refuses through `element_root` ("taken out by `take`
from `xs`"). A method's result `in self@home` is left to the rules it had: `std`'s are
elements, placed where they are stored. `tests/run/hazards_region_homes` has all six, clean
under ASan and UBSan.

## Where the code is

| What | Where |
|---|---|
| A local lent to a call that hands it back `in` its home | `built_and_left`, `taken_args`, `lent_root`, `bound_from` in `crates/dz_flow/src/placement.rs` |
| A container's element handed back the same way | `lets_go`, `element_root` in `crates/dz_flow/src/placement.rs` |
| `take`, `replace` | `crates/dz_project/src/std/core/take.dz`, `replace.dz` |
| The run test | `tests/run/hazards_region_homes` |

**Done when** the four forms run clean with regions on, and `tests/run/hazards_region_homes` has them.
