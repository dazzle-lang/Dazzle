---
id: T-0815
title: A `const &str` cannot be changed through a reference
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-38](../audit-2026-12-22.md#aud-38): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`

**Done** (2026-12-23): a `&mut` of a text or a slice is a pointer to where it is kept. A `&` of one is
still the view itself in C, since nothing is written through it. One function says which a type is,
`lends_view` (`crates/dz_c/src/types.rs`), where some twenty places of the lowering each asked whether
what a reference refers to is a view, whatever the reference's writability. Reading through such a
pointer goes through `viewed` (`crates/dz_c/src/lower.rs`), and a `&mut` given where a `&` is wanted
reads the view there. A `Box` or `Rc` of a text is read too.

`tests/run/view_places` changes a `const &str`, a `&str` and a `&[]i32` through an element, a field, a
parameter, a loop, an optional, a union's payload, a trait's and a `virtual` method, a view struct, a
closure, a `Box` and `replace`, with the same output from TCC, clang, GCC and MSVC. It closes what was
left of T-0912.
