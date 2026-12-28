---
id: T-1486
title: A function that changes what a `#[thread_local]` static owns cannot be spawned
milestone: M22
status: done
kind: bug
area: language
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs. For the owner to decide.

```dz
#[thread_local]
static NOTES: String = String()

fn work(n: i32) kills NOTES {
    NOTES = format!("{}", n)
}

fn main() {
    let mut t = spawn(work, 100)      // DZ0568: "this function kills `NOTES`, and the function type allows nothing"
    t.join()
}
```

A thread's own static is built for it and dropped with it, so what `work` ends is the new thread's `NOTES`, which nothing outside
that thread can point into. `spawn`'s parameter is `fn(..A)`, whose clause allows nothing, and no clause can be written there, so a
spawned function can use a thread's own `String` or `List` only by reading it, or inside `unsafe`.

§6.7 and §7.7 name the entry points whose kills no caller has to be told: `main`, a `#[test]` and a `#[bench]`.

**Recommended:** a spawned function is one more entry point, for the kills of `#[thread_local]` statics alone. A plain static is
refused already, `DZ0592`, and one that synchronises has nothing to kill from outside.

**Done 2026-12-28**, as recommended (D-0275, r523). The call of `spawn` is checked with a parameter whose type allows what the given
function kills of `#[thread_local]` statics, and no more. `tests/run/spawn_thread_statics` runs it, and
`tests/errors/spawned_function_kills.dz` has what stays refused.

## Where the code is

| What | Where |
|---|---|
| a function held to a function type's clause | `DZ0568`, `FN_KILLS_TOO_MUCH`, in `crates/dz_flow/src/ties*` |
| what `spawn`'s argument may kill | `entry_of_a_thread` in `crates/dz_check/src/check/calls.rs` |
| `spawn` | `crates/dz_project/src/std/sync/thread.dz` |
