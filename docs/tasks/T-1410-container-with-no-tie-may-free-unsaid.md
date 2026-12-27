---
id: T-1410
title: A container by hand with no tie may free what a reference views, and nothing asks it to say so
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `examples/ownership` had it, and says its clauses now (T-1411). A struct with an `own` pointer and no `tie` gives `&T in self@*` from `get`,
and its `grow` frees the array through C's `free`. Today's check goes by the ties, so neither `grow` nor `push` is asked for a `kills`, and a reference got before a `push` is read after it: heap-use-after-free under AddressSanitizer.
The mistake is in a container that uses `unsafe`, and the caller who meets it wrote none.

The program is the example as it was in r508, with one `get` before a `push`. It goes with T-1403 to T-1409: the new checker closes it.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/container_by_hand_frees_unsaid.dz`.
