---
id: T-0694
title: A C call that needs the main thread is not counted inside unsafe, so its function may lack #[main_thread]
milestone: none
status: done
kind: bug
area: checker
---

Safe code that was wrong, found reviewing the raylib binding (2026-12-15). §22.5: a function
that calls C its recipe does not mark thread-safe is `#[main_thread]`, and `unsafe` vouches
for a static touched inside it, never for which thread a function runs on. The checker drops
the call all the same when it is inside `unsafe`: the binding's

```dz
#[main_thread]
pub fn compute_md5(data: &[]u8) -> [4]u32 {
    unsafe {
        let h = native::ComputeMD5(data.ptr as ^mut u8, count(data.len))
        return [h[0], h[1], h[2], h[3]]
    }
}
```

is refused with DZ0593, "nothing in the body needs the main thread", though `ComputeMD5`
writes a static buffer; without the attribute it checks, and a `spawn` may run it on any
thread. The binding moved each such call out of its `unsafe` block so the attribute holds.

## Where the code is

| What | Where |
|---|---|
| The need noted, and dropped inside `unsafe` | `crates/dz_check/src/check.rs`, `needs_main_thread_as`: the last `if self.unsafe_depth == 0` ignores `call`, which the `parallel for` branch above it honours |
| The rule | spec §22.5, "What needs no `#[main_thread]`" |

## Done means

A call inside `unsafe` that needs the main thread is held to `#[main_thread]` as one outside
it, and a static touched inside `unsafe` still is not; a `tests/errors` case for each, the
`typed/` pair holding the static case. `std` and the example bindings may need the attribute
added where this was hiding it: `dz check` every example.

**Done by T-0707** (2026-12-15), which this duplicates: a call inside `unsafe` counts, a C
call as a `#[main_thread]` function's, and the case above without `#[main_thread]` is DZ0592
(checked 2026-12-16 on the binding's `compute_md5`, its call moved into `unsafe`).
