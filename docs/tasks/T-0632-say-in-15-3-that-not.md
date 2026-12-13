---
id: T-0632
title: Say in §15.3 that @(...) is not built
milestone: none
status: done
kind: feature
area: language
---

§15.3's `@(...)` picks one signature of an imported C++ overload; `describe@(i32)(7)` is
`DZ0201` at the `@`, and the recovery adds a second error at the end of the file.
**Settled (2026-12-13, the user):** not built until a library needs it (Rust has no
overloading; bindgen renames overloads); §15.3 says it is not built, as §15.5 does
`#[export]`. The second error is a parser cascade, against invariant 6: fixed with it.

**Built (2026-12-13).** §15.3 says `@(...)` is not built. The parser reads `@(` after an
expression as that suffix: one `DZ0223`, "not built yet", over the signature, which it steps
over to its closing `)`, so the call after it parses as a call. Inside a macro's arguments it
was two errors, the second at the end of the file. `tests/errors/overload_signature_not_built.dz`
holds both places; `dz explain DZ0223` has a wrong and a right program.

| Where | |
|---|---|
| `crates/dz_parse/src/expr.rs`, `parse_postfix` | the `TokenKind::At` arm |
| `crates/dz_diag/src/codes.rs`, `explain/parser.md` | `OVERLOAD_SIGNATURE_NOT_BUILT`, DZ0223 |
| `docs/spec/15-c-interoperability.md`, §15.3 | the rule |
