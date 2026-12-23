---
id: T-0871
title: Corrections to the spec and the other documents
milestone: none
status: done
kind: bug
area: language
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-88](../audit-2026-12-22.md#aud-88): **low**, ran, or read where marked. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0794 (AUD-11).

## Done (2026-12-23)

Every correction AUD-88 lists is made in the document it names, each checked against the compiler before it was
written. T-0272 no longer says the mirror of its bug was refused already. The README's samples, fenced as Rust for
the colours GitHub gives them, are now held to what the other documents' are, `crates/dz/tests/doc_examples.rs`. The Rust version in `Cargo.toml` is
followed up in a commit of its own: the true one, 1.88, which the locked dependencies need, turns on lints that ask
for seventy small edits.
