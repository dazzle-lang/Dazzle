---
id: T-0515
title: Profiler: lock waits, thread start costs, drops per type
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09): asked for in the first report by the user.

Time each thread waits on each `Mutex`, by the line that locked it; how long each thread
took to start and to join; time spent in each type's drop and how many ran, measured by the
compiler around the drop calls it emits, as it measures functions (T-0510).
