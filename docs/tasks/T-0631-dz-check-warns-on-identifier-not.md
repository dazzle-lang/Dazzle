---
id: T-0631
title: dz check warns on an identifier not in NFC form, with a fix
milestone: none
status: open
kind: feature
area: lex
---

§2.4 says identifiers compare by exact code points, as built (`café` in NFC and in NFD are two
names), and that the formatter warns on one not in NFC form, which is not built; the
formatter only changes layout (invariant 10). **Settled (2026-12-13, the user):** exact
comparison stays (Rust normalises names to NFC instead); `dz check` warns on an identifier
not in NFC form, with a certain fix that rewrites it in NFC.

| Where | |
|---|---|
| `crates/dz_lex/src/lexer.rs` | identifiers |
| `docs/spec/02-lexical-structure.md`, §2.4 | the rule |
