---
id: T-0516
title: Profiler: Asyncify's cost per frame on the web
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's and T-0500's design (settled 2026-12-09), after the web builds (T-0501).

What Asyncify costs, in the build that has it: "the profiler would say that asincify is using
1ms per frame". Measured: the unwind and rewind at each yield, from timestamps at the yield,
when the unwind reaches the browser, when the browser wakes it, and when the rewind is back
(the middle two through Emscripten's JavaScript hooks). Estimated: the instrumented
functions' own checks, from the list Emscripten gives of them, their call counts, and a cost
per call measured at start-up. The report says which part is which, per the program's own
frame zone, with the `.wasm`'s size beside it.
