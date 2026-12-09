---
id: T-0514
title: Profiler: a trace for Perfetto, and dz profile diff
milestone: M14
status: open
kind: feature
area: tooling
---

Part of T-0442's design (settled 2026-12-09).

A trace Chrome's or Perfetto's viewer opens, written beside the report: zones and slow calls
on a timeline per thread, with the log's lines on it. And `dz profile diff a.json b.json`:
what got slower, bigger or more frequent between two runs, two commits or two builds.
