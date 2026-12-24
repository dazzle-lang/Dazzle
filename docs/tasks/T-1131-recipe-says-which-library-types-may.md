---
id: T-1131
title: A recipe says which of a library's types may go to another thread
milestone: M22
status: done
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-32](../audit-game-2026-12-24.md#game-32), answered by the owner on 2026-12-24.

Decided in D-0236: **`send = ["Stream"]` in a library's section of `dazzle.toml` names the C types that may be given to another thread**, so a handle over one is `Send`. The recipe vouches for it, as `keeps` and `frees` do. A name that is no type of the library is an error.

## Where the code is

| What | Where |
|---|---|
| the key read, per target too | `crates/dz_project/src/native_keys.rs`, `"send"`; `CppLib::send`, `Trust::send` |
| an entry held to the header | `crates/dz_project/src/lib.rs`, `unknown_types`; `dz_cppimport`'s `Header::type_named` |
| the types it names | `crates/dz_check/src/lib.rs`, `TypeTable::foreign_send`, filled in `collect_foreign` |
| the answer | `crates/dz_check/src/threads.rs`, `named_crosses` |
| the help that names the key | `crates/dz_check/src/bounds.rs`, `DZ0531` |

**Done** (2026-12-24). `Send` was worked out from a type's fields already, and a handle's, which has none,
answered no; the recipe's word is asked before that. A `Share` question never reaches it. T-1194 made the word hold for an
owned one alone.

Tests: `tests/run/foreign_send`; `tests/run/interop.rs`, `a_recipes_send_reaches_its_own_types_alone`.
