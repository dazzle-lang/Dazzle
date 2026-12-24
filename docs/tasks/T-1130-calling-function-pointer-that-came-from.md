---
id: T-1130
title: Calling a function pointer that came from C is unsafe
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

From [GAME-30](../audit-game-2026-12-24.md#game-30), answered by the owner on 2026-12-24.

Decided in D-0235: **A function pointer that C gave is called in `unsafe`.** Nothing says that it is of the type its declaration has, and every loader (`dlsym`, `SDL_GL_GetProcAddress`) returns one that is not. A Dazzle function, or a closure, given to C and called in Dazzle is as before. This breaks programs that call one in safe code.

## Where the code is

| What | Where |
|---|---|
| the type's flag, and what fits what | `crates/dz_hir/src/ty.rs`, `Unsafe`, `assignable`, `same_clauses` |
| C's function pointers have it | `crates/dz_check/src/lib.rs`, `foreign_ty`, `loader_fn`, `same_thread_fn` |
| a function named as a value | `crates/dz_check/src/check/paths.rs`, `value_unsafe` |
| the call | `crates/dz_check/src/check/calls.rs`, `is_unsafe`; the main thread's, `needs_main_thread_as` |
| a value where a safe one is wanted | `crates/dz_check/src/check/coerce.rs` |
| the type written | `crates/dz_parse/src/ty.rs`, `fn_type`; `TypeKind::Fn::is_unsafe` |

**Done** (2026-12-24). `unsafe fn(…)` is a function type called in `unsafe`. The flag is no part of a type's
identity, as `#[main_thread]` and `kills` are not: it changes neither the C type nor an instance, and an
`impl` or a container's argument of one is not the other's (`same_clauses`). Every C function pointer has
it, at any depth of a type; a Dazzle function, and a closure, do not. GAME-22's cast stands beside it: `f as
^void as fn(…)` in `unsafe` is where a pointer's real type is said.

Three holes beside it are closed too. An `unsafe fn` named as a value lost its `unsafe`, and so did a C
function its recipe lists in `keeps`. `let free = c::free_person` made a function that could be called twice on
one pointer. And a call through a `#[main_thread] fn` value inside `unsafe` was not the main thread's, which
is where every call of glad's would now be.

What a binding changes:

- a binding over glad, or another loader's globals: each call in `unsafe`;
- a struct of Dazzle's holding C's pointer: its field is `(unsafe fn(…))?`, or the pointer is given its type
  where it is read;
- a callback that C passes a callback to: its parameter is `(unsafe fn(…))?`;
- giving C a function, in a call or a C struct's field, and comparing one with `none`, change nothing.

In the repository, `examples/sdl3`'s renderer alone called one.

Tests: `tests/run/function_pointers`, `cinterop`, `c_behind_cpp`, `cpphazards`;
`tests/errors/unsafe_fn_*.dz`; `c_interop_hazards_are_refused`; `tests/workspace/typed/src/unsafe_fns.dz` and
`typeerrors`; the parser's and formatter's `ties.dz`.
