---
id: T-0874
title: Every container with every kind of element
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-03](../audit-2026-12-22.md#test-03), which says what to cover.

The script the audit used is `tools/matrix.py`. Left: a C type aligned to 32 among its types, `-Werror`, and a run of it in CI once AUD-04 and AUD-38 are fixed.

Related: T-0787 (AUD-04), T-0815 (AUD-38).

**Closed** (2026-12-28). It has `i8`, `u16`, `u64`, `f64`, an optional text, a struct of parts and a C struct aligned to 32 among its types, builds with every warning an error, and takes `--mode=cl`.
All of it was run with clang under AddressSanitizer, regions on and off, with gcc and with cl on Windows, and with clang on Linux: nothing wrong but what is no program, listed in `SKIP` with why.
CI runs it in the job of the sanitizers, regions on and off, from the commit of T-0877.
