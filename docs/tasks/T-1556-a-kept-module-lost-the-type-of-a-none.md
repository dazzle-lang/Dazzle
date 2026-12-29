---
id: T-1556
title: A module kept from the last build lost the type of a none it hands to C
milestone: M12
status: done
kind: bug
area: backend
filed: 2026-12-29
---

Reported from a real project. A module that passes `none` for a C function pointer built once, and after any edit of another module its C did not: `dz_none__opt_fn1_i32_i32` was declared nowhere, until the module itself changed or `build/`
was deleted. `dz check` had nothing to say.

`dz_none__X` is written with the definition of the type `X`, and such a `none` names `X` nowhere else. What a file needs of the types knew that since T-0702; what is kept of the last build's pieces looks the words up by itself, and did not,
so `X` was dropped with the types nothing uses. Both ask one function now.

`fuzz_incremental.py` left out every program with a C library, so it could not meet this. It takes those of `tests/run` now: it finds this in the compiler before the fix, and 40 projects edited 189 times found nothing in the one with it.

## Where the code is

| What | Where |
|---|---|
| The type a name is written with | `written_with`, `crates/dz_c/src/types.rs` |
| What is kept of the last build | `Reach::named`, `crates/dz_c/src/pieces.rs` |
| The test | `callback_left_out`, `tests/run` and `crates/dz/tests/incremental.rs` |
