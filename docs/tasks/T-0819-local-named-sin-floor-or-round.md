---
id: T-0819
title: A local named `sin`, `floor` or `round` breaks the build
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-42](../audit-2026-12-22.md#aud-42): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0790 (AUD-07).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/num.rs`, about line 26

**Done** (2026-12-23): a local, or a parameter, called what a function its body's C calls is called
gets a `_` in the C, as one named `free` had. That is the mathematics (`is_libm`,
`crates/dz_c/src/names.rs`, which `num.rs` holds itself to), `memcpy` and its like, and the types of
`<stdint.h>`, which a local hides from a cast. The runtime's functions could have been given names of
their own instead, as the audit suggests, but every call would then go through one more function in a
debug build.

The same happened with a C library's functions, `let area = shapes::area(a)` before another call of
it, so a body's locals are also kept apart from the functions, variables and types of an imported
library that the body uses (`library_names`, `crates/dz_c/src/lower.rs`).

`tests/run/library_names`, and `tests/run/c_name_clash` for an imported library's.
