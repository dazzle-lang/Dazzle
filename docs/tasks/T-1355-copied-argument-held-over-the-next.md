---
id: T-1355
title: An argument copied by value is held to be read after the arguments that follow it
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

RV-27 of the audit. Valid code, refused (`DZ0413`): `f(l[2], add(&mut l))` with `i32` parameters. The C reads `l[2]` first, and `l[2] + add(&mut l)` is accepted.

## Built

An argument of plain data that holds no view, given to a parameter that takes it by value, is read where it is evaluated, and nothing after it can end it. One that is lent, or holds a
view, is held until the call as before, and so is one a `parallel` call takes, which other threads read. `println!`'s arguments are lent, so `println!("{} {}", l[2], add(&mut l))` stays refused.

## Where the code is

| What | Where |
|---|---|
| the argument loop | `call_inner` in `crates/dz_flow/src/ties/body/calls.rs` |
| which argument is copied | `copied_as_it_runs` there |
| the tests | `tests/errors/argument_lent_over_the_next.dz`, `tests/run/argument_copied_before_the_next` |
