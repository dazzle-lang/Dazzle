---
id: T-1402
title: The web's CI job gives its longest program too little time on a slow machine
milestone: M18
status: done
kind: bug
area: tests
filed: 2026-12-27
---

`master`'s `web` job failed at `f9c18616`: `roguelike_sim` was still running after two minutes. It was not stuck, and no slower than before. That machine took half again as long over the whole job as the last one that passed it (495 s for 318). On Windows, run in turn with the compiler of the push before, the
program takes 37 s with either, and 24 runs of it all ended with the right output.

The limit is there to name a program that hangs (T-0930), so it is five minutes now.

## Where the code is

- `crates/dz/tests/run/web.rs`: `web_run`
