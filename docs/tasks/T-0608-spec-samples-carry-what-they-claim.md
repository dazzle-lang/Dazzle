---
id: T-0608
title: The spec's samples carry what they claim: an expected error code or output, checked by doc_examples
milestone: none
status: done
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

## Done (2026-12-15)

A claim has one form, the compiler's own: `// error[DZ0501]: why` on the line the error is at.
A sample that makes one is checked by `dz check` whole, and must give exactly the claimed codes
at the claimed lines and no other error, so the lines it marks `fine` are held as well. One
that is declarations then statements, or statements then declarations, is checked with the
statements in a function opened and closed on lines of their own (`as_program`), so every
error's line is the sample's. A program may also claim `// panics` at a line, or what it
prints in a ```` ```text output ```` block after it, and is then built and run. A comment
that begins `error` in any other form fails the test, so no claim is written where it goes
unchecked. A claiming sample may elide nothing and name no library.

The spec's 37 error comments were rewritten in that form, the 17 with no code given the one
the compiler gives, each read against its comment; 15 samples were completed with the
declarations they used and never wrote. §12's "prints n is 10 twice" is a `text output` block.
The sample in §9 that said "panics … if it fails" was conditional, and now reads "a panic
naming this line, if it fails".

What the task left to settle:

- **Speed.** One `dz check` per claiming sample, about 40, and one build and run per program
  that claims a run: the test takes about 25 s, run beside the rest of `dz`'s tests. No batching
  was needed.
- **Sketches** stay capped at 30 (14 in the spec). A claim in a sketch is not checked, so a
  sketch is no way out of checking a claim, only out of being code.

Found on the way: a declaration inside a function body is dropped with no error (T-0667).
Rules the spec states in prose with no sample are not yet held; per the task, the revision
that next touches such a section adds one.

| What | Where |
|---|---|
| Claims read and checked | `crates/dz/tests/doc_examples.rs`: `claims`, `as_program`, `errors_by_line`, `error_claims_wrong`, `run_claims_wrong`, `output_after` |
| Tests of the checks themselves | same file: `a_claim_is_read_in_one_form`, `a_run_is_held_to_its_claims` |
| How a reader is told | `docs/spec/00-how-to-read-this.md`, the paragraph on samples |

