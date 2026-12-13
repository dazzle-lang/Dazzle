---
id: T-0631
title: dz check warns on an identifier not in NFC form, with a fix
milestone: none
status: done
kind: feature
area: lex
---

§2.4 says identifiers compare by exact code points, as built (`café` in NFC and in NFD are two
names), and that the formatter warns on one not in NFC form, which is not built; the
formatter only changes layout (invariant 10). **Settled (2026-12-13, the user):** exact
comparison stays (Rust normalises names to NFC instead); `dz check` warns on an identifier
not in NFC form, with a certain fix that rewrites it in NFC.

**Built (2026-12-13).** The lexer warns, `DZ0113`, on an identifier with a character outside
ASCII that is not in NFC form, checked with `unicode-normalization` (the crate rustc uses for
its own NFC), a new dependency of `dz_lex`. The fix writes the NFC form and is certain, unless
that form is a keyword. An ASCII identifier is not checked, so the cost falls only on the
others. It is one warning a name in a file, at its first use, whose fix writes every use, so a
file pasted in NFD is not a warning at each use. `crates/dz_lex/tests/lex.rs`'s
`an_identifier_not_in_nfc_form_is_a_warning_with_its_nfc_as_the_fix` pins it; `dz explain
DZ0113` has a wrong and a right program.

| Where | |
|---|---|
| `crates/dz_lex/src/lexer.rs` | `ident`, `not_nfc` |
| `crates/dz_diag/src/codes.rs`, `explain/lexer.md` | `IDENT_NOT_NFC`, DZ0113 |
| `docs/spec/02-lexical-structure.md`, §2.4 | the rule |
