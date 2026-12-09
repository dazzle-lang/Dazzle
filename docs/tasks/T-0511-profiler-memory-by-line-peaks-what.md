---
id: T-0511
title: Profiler: memory by line, peaks, what was live at the peak, region sites, leaks
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09), after T-0510.

Allocations charged to the Dazzle line that asked for them, not `std`'s: the compiler passes
the site as it passes `#location`; heap against region, count and bytes; memory in use, its
peak, and what was live at the peak by line; each region site's peak (the regions track
their sites already, D-0156); leaks, as `--track-memory` finds them. In the report and the
JSON.
