---
id: T-0703
title: "dz bind run again over a binding takes an unsafe fn for a missing function and exports again a type its review took out of the export list"
milestone: none
status: done
kind: bug
area: tooling
---

Found running `dz bind native --out .` over raylib's binding once its last functions were
written (2026-12-15). It should have added nothing, and it did two things wrong:

- It added `mem_realloc` and `mem_free` to `src/added.dz` again. The review had made them
  `pub unsafe fn`, and `is_fn_line` read `pub fn` and `fn` alone, so their doc comments'
  `The library's` lines were not taken for functions the binding has.
- It put `ModelAnimation` back in the export list. raylib 0.2.0's review took it out, since
  the binding's `ModelAnimations` owns the library's, and a run again could not tell a type a
  person took out from a type the header added.

## Done

A function's line may be `pub`, `pub(…)` or neither, and `unsafe` or not. A library type the
binding's source writes as `native::Name`, which is what every binding calls its library, is
one the binding knows, so it is not exported again. `a_binding_follows_its_header` makes a
function `unsafe` and takes a struct out of the export list, and the second run adds neither.

## Where the code is

| What | Where |
|---|---|
| Reading a binding that exists | `crates/dz/src/bind.rs`, `read_have`, `is_fn_line` |
| The run again | `crates/dz/src/bind.rs`, `again` |
| The test | `crates/dz/tests/run.rs`, `a_binding_follows_its_header` |
