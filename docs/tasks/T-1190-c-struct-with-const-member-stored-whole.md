---
id: T-1190
title: A C struct with a `const` member could not be stored whole
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-18). `struct K { const int k; int m; }` is a value Dazzle copies as any other, `b = c::K{ k: 6 }`, but
the C it wrote was `b = t`, which C refuses of a struct with a `const` member, and of anything that holds one: a list's element,
an optional, a tuple, a union's payload, a struct's field, a `static`. clang and gcc failed and tcc warned. A C++ header's class
worked, its C struct being Dazzle's own. Reading the member by reference, `println!`, warned too, of a dropped `const`.

## Where the code is

| What | Where |
|---|---|
| the types it is about | `crates/dz_check/src/lib.rs`, `foreign_consts` and `holds_const` |
| a store by bytes | `crates/dz_c/src/types.rs`, `put`, `put_text` and `const_store`, keyed by C type |
| every whole store of a lowered body | `crates/dz_c/src/lower.rs`, `put_in` and `stored`; a compound literal's in `push` |
| the address of a `const` member | `crates/dz_c/src/lower/places.rs`, `field` |

**Done** (2026-12-25). Such a value is stored by `dz_put__T`, a `memcpy`; any other keeps its `=`, so no program without such a
struct changes. Writing the member itself stays refused (`DZ0711`), as the header asks. clang's newer warning for a struct with a
`const` member declared before its bytes are given is off in the C Dazzle writes.

Found beside it and older, not fixed here: a C function called straight in a `parallel` block is `DZ0801`, not built yet.

Tests: `tests/run/c_members`, `whole_values`.
