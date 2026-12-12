---
id: T-0608
title: The spec's samples carry what they claim: an expected error code or output, checked by doc_examples
milestone: none
status: open
kind: feature
area: testing
---

Most of the 38 findings of 2026-12-12 (T-0568 to T-0605) were sentences in the spec that no
test held: "is an error", "panics naming the line", "is one pointer", "runs each base's drop".
`crates/dz/tests/doc_examples.rs` checks that the spec's and the docs' samples compile, or that
a sample meant to fail fails, but not *what* a sample claims.

A sample could say it, in the form `tests/errors/` already uses:

- `// expect: DZ0413` on a sample that must fail: the test checks that exact code, at that line.
- An expected output after a sample that runs (a fenced `text` block marked as its output, or
  `// prints: …` on a line): the test builds and runs it, and compares.

Then the claim is the test: a compiler change that breaks a rule the spec states fails CI, and
the spec cannot drift from the compiler unseen, as it did before r258. Where a rule is stated in
prose with no sample, the revision that touches that section adds a short one.

Things to settle while building it: how a sample that needs a C compiler to run is kept fast
(a few hundred programs; perhaps one build of many samples), and how a sketch (`sketch` fence,
capped at 30) stays allowed without becoming the way out of being checked.

Proposed on 2026-12-12, with T-0607 and T-0609.

## Where the code is

| Where | |
|---|---|
| `crates/dz/tests/doc_examples.rs` | how samples are found, classified and checked today |
| `tests/errors/*.dz` | the `// expect:` form to reuse |
| `docs/spec/` | the samples, and the prose rules that need one |
