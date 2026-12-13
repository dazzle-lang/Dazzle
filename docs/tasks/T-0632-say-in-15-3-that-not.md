---
id: T-0632
title: Say in §15.3 that @(...) is not built
milestone: none
status: open
kind: feature
area: language
---

§15.3's `@(...)` picks one signature of an imported C++ overload; `describe@(i32)(7)` is
`DZ0201` at the `@`, and the recovery adds a second error at the end of the file.
**Settled (2026-12-13, the user):** not built until a library needs it (Rust has no
overloading; bindgen renames overloads); §15.3 says it is not built, as §15.5 does
`#[export]`. The second error is a parser cascade, against invariant 6: fixed with it.
