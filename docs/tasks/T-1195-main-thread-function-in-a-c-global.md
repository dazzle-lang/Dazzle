---
id: T-1195
title: A `#[main_thread]` function in a C global asks for `same_thread`
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Decided in [D-0260](../decisions/D-0260-c-global-that-holds-a-callback.md), the owner's call, 2026-12-24. The audit of the same
day found `c::g_tick = on` accepted for a `#[main_thread]` `on` (`t4/cb_global`), though the library may call it on any thread.

## Where the code is

| What | Where |
|---|---|
| the globals it holds for | `crates/dz_check/src/lib.rs`, `TypeTable::foreign_hooks`, filled in `collect_foreign` |
| what may be stored in one, and `&mut` of one | `crates/dz_check/src/check/main_thread.rs`, `hook_type`, `refuse_hook_lent` |
| a `same_thread` entry that names a global | `crates/dz_project/src/lib.rs`, `unknown_callbacks` |

**Done** (2026-12-24). A field of a global struct, an element of a global array and a struct filled in Dazzle were refused
already, by the types of the fields; the global itself was not.

Tests: `tests/run/c_members`, `hooks`; `tests/run/c_members.rs`, `a_main_thread_function_is_refused_in_what_c_calls`.
