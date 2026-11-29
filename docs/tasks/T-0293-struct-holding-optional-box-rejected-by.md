---
id: T-0293
title: A struct holding an optional Box is rejected by the C++ compiler
milestone: none
status: open
kind: bug
area: codegen
---

`struct Opt { pub value: i64  pub next: Box<i64>? }` checks, and the C++ compiler rejects it:
the emitter writes `static_assert(__is_trivially_copyable(Opt), …)`, since Dazzle takes the
struct for plain data, and C++ does not (`DZ0803`). Found 2026-11-29; it was so at `cebc50a`.

A `Box` can already be `null` (spec §14.5), so `Box<T>?` is two ways to be empty, and 16 bytes
where `Box<T>` is 8. Whether to refuse it as `(^T)?` is refused (`DZ0576`) is the user's to
decide, and would fix this for a written type.
