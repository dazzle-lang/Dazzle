---
id: T-0573
title: A `(&T)?` is two words in C where the spec makes it one pointer
milestone: none
status: done
kind: bug
area: codegen
---

Spec §9.3 and D-0138 say an optional reference, `(&T)?`, is one pointer, null meaning absent.
The C backend writes `{ bool has; T* value; }`, as for any other optional: twice the size, in
every struct and list that holds one.

**Built (2026-12-13).** `(&T)?` and `(&mut T)?` are the pointer, `NULL` for `none`:
`typedef blk_Unit* opt_r_blk_Unit`, 8 bytes where it was 16. `Gen::niche` says which optionals
are their payload's own bits, a function pointer (T-0381) or a reference C holds as one
pointer; `&str`, `&[]T` and a trait object are two words and keep the flag. Where a
reference becomes an optional one, the C says it is not null (`DZ_ASSUME`): without it
clang tested `&m_values[slot]` against null in `words`' inlined `get_mut_str`, which the
constant `has` had folded away, and `words` and `ecs_frames` ran 1% more instructions.
Reflection still calls it an `Optional`, its one field the reference at offset 0, and
`has_value` reads a row with no `has` as the pointer. `tests/run/optional_refs` pins it.

**Measured** (`bench_ab --instructions`, Linux, against f48cb2b8; not on Windows): with
clang every bench program the same, 1.0000x. With gcc, `words` 0.990x and `json` 0.993x,
and `ecs_frames` mixed over its forms on the same code: the default and `fresh alone`
1.0075x, `kept lent` and `kept alone` 1.0047x, the two `buffered` 0.993x, all within the
1% that counts as worse. The extra instructions are in `snapshot`, which holds no optional
reference: gcc's inlining of the query around it moved. Without `DZ_ASSUME` gcc's default
form was 1.0054x and `kept alone` 1.0084x; with gcc 13's `assume` attribute the same as
the `__builtin_unreachable` form.

| Where | |
|---|---|
| `crates/dz_c/src/types.rs`, `Gen::niche`, `fn_niche` | which optionals are their payload's bits |
| `crates/dz_c/src/lower.rs`, `coerce` (`T` into `T?`), `opt_parts` | making and reading one |
| `crates/dz_c/src/runtime.rs`, `DZ_ASSUME` | a reference is never null, said to C |
| `crates/dz_c/src/reflect.rs`; `std/reflect/type.dz`, `has_value` | reflection of one |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
