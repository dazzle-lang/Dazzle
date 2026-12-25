---
id: T-1146
title: A view into a C global with a tag outlives a call into C that writes it
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Finding CT-13 of the C interop audit. Safe code, accepted, that reads a `bool` of value 2:

```dz
switch c::g_val {
    case flag(&b) {
        c::set_whole(2)
        println!("{}", b)
    }
    default {}
}
```

## Built

A call that may run C, itself or by what it calls, a function value, a trait's method, a `drop` or a callback C was given, ends the
references into every C global whose type has a tag, and into every global C++ object, `DZ0413`. A call of the program's own given such a
reference is `DZ0420`. In a function with a parameter that may refer to one, a call into C ends what it had of it.

Not covered: a global reached by a raw pointer, `unsafe { &c::g_ptr^ }`, which the `unsafe` vouches for. Refused though right: a member of a
local handed on as `&v`, in a function that calls C and then reads it.

## Where the code is

| What | Where |
|---|---|
| what a call may do, over the whole program | `into_c`, `c_runs`, `c_globals`, `calls_c` in `crates/dz_flow/src/rc_writes.rs` |
| what it ends | `written_by_c`, `ended_by_c`, `freed_through_an_rc` in `crates/dz_flow/src/ties/body/handles.rs` |
| the C globals | `foreign_statics` in `crates/dz_check/src/lib.rs` |
| the tests | `tests/c_soundness/c/global_*.dz`, `tests/c_soundness/cpp/global_*.dz` |
