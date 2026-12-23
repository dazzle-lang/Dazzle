---
id: T-0930
title: The web's CI job hangs on a program whose main never yields
milestone: M18
status: done
kind: bug
area: tests
filed: 2026-12-23
---

`master`'s `web` job ran for six hours on 2026-12-23, until GitHub stopped it, and had hung on every
run since `bdfd6005` (T-0799); each push before that cancelled the one hanging, so none said so.

`tests/run/exit_on_a_thread`, added there, has a `main` that loops and never yields. On the web a
thread's `exit` is a message to the page's main thread, which reads it when `main` lets the browser
run, so it never did.

## Where the code is

- `crates/dz/tests/run.rs`: `HOST_ONLY`, `web_run`, `output_within`
- `.github/workflows/ci.yml`: the `web` job

## Done (2026-12-23)

The runtime is right: a `main` that sleeps, or draws a frame, hears the `exit`, and the page ends.
`exit_on_a_thread` is in `HOST_ONLY`, and `exit_on_a_thread_yielding`, the same with a `main` that
sleeps on each turn, runs on every platform. A program still running on the web after two minutes
fails by name, and every CI job stops after two hours.

The same run's `macos` job was never given a machine by GitHub, so it tested nothing.

The hang hid a failure: `literals_cast_wide` casts to an `isize`, 32 bits on the web, and now has an
`expected.web.txt`.
