---
id: T-0588
title: `construct(dst, args...)` takes at most one value
milestone: none
status: done
kind: bug
area: stdlib
---

Spec §14.3 writes `construct(dst, args...)`. The compiler accepts `construct(dst)` and
`construct(dst, value)`; a third argument is `DZ0504`. Either the spec's spelling or the
intrinsic changes.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The spec changed, to what the language has always been: no decision gave `construct` a
constructor's arguments, no program ever compiled with them, and every `construct` in `std` is
`construct(dst, value)` or `construct(dst)`. §14.3 now writes `construct(dst, value)`, with
`construct(dst)` building one at its defaults, and says a constructor's arguments make the
value it is given, `construct(m_data[i], T(a, b))`. No program's meaning changes, so it is no
revision of its own. `DZ0504` for a third argument now says so in its help; the typeerrors
case that passed three holds it.

| Where | |
|---|---|
| `docs/spec/14-memory-and-allocators.md`, §14.3 | the spelling |
| `crates/dz_check/src/check.rs`, the arity check of builtins | the help |
| `crates/dz_check/src/check.rs`, `builtin_arity` | `construct` takes 1 or 2 |
