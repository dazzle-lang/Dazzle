---
id: T-1523
title: A fuzzer for text that dies where static text is promised
milestone: M12
status: done
kind: feature
area: testing
filed: 2026-12-28
---

No fuzzer wrote a `const &str` behind a `&mut`, so none could find T-1519. `tools/fuzz_static_text.py` does, and asks of each program that
`dz check` accepts whether a text promised to be static still reads as one after the text written was freed.

Of 600 cases, seed 1, the compiler from before T-1519 accepted 108, and 79 of them were holes. The one with it accepted none that was,
of 3,000 of seed 2, 79 accepted. CI runs 400 on Linux.
