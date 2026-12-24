---
id: T-1117
title: The random programs end their functions in every way
milestone: M22
status: done
kind: feature
area: testing
filed: 2026-12-24
---

`tools/fuzz_mix.py` wrote only functions that end in a `return` with a value, and none that may fail. So
1,100 programs in a row were clean and could not have met GAME-29, where what a `!-> void` function's last
statement looked into was never dropped (T-1090).

**Done** (2026-12-24). A function may now return nothing, may fail, or both, and ends in any statement: an
`if let`, a `switch`, a loop that only a `return` leaves, a call whose failure is its own, or branches that
each return. It fails with messages that read what is about to be dropped, and what fails is handed on
with `or return`, ignored, or handled in a block. `main` prints each failure's message.

Checked against the compiler from before T-1090 to T-1094: 200 programs from seed 80000 found 31 wrong,
crashes and values never dropped. The compiler with those fixes runs the same 200 clean.

600 more from seed 71000 (10,334 functions) ran clean on it with clang and AddressSanitizer, with and
without regions, and with TCC, GCC and MSVC. Not run on Linux or macOS, nor through Cranelift.
