---
id: T-1487
title: A function that returns a number it took out of a container cannot be written
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs, writing a stack machine. In 0.6.0 as released:

```dz
fn last(xs: &mut List<i32>) -> i32 kills xs@items {
    return xs.pop() or 0          // DZ0421: `last` returns what `xs` owns: write `in xs@home`
}
```

With `-> i32 in xs@home`, which `dz fix` writes, it is `DZ0582`: the result is `i32`, which owns no memory, so it has no home.
So neither is accepted. The same for a struct, an enum, a union or an optional that owns nothing; for `remove_at`, `Deque::pop_front`,
`HashMap::remove`; for a method, `return stack.pop() or 0`; and with the value held in a `let` first.

§6.7: a value that owns no memory has no home, so nothing is to be said.

**Until then:** make the value anew, `return (xs.pop() or 0) + 0`.

**Done 2026-12-28 (r514)**: a result that owns no memory is asked nothing of its home. `tests/run/numbers_taken_out`.

## Cause

The check of what is returned asks which input's home the value came from, and not whether the result's type owns memory, as the
check of `@home` in a signature does.

## Where the code is

| What | Where |
|---|---|
| `DZ0421` for a result | `missing`, from `found.returned`, in `crates/dz_flow/src/ties/report.rs` |
| whether a type owns memory | `owns_memory` in `crates/dz_check/src/ties.rs` |
| `DZ0582` | `crates/dz_check/src/ties.rs` |
