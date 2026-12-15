---
id: T-0699
title: The roguelike's inspector reads an isize and a usize as 8 bytes, which is garbage on the web
milestone: none
status: done
kind: bug
area: examples
---

`every_program_runs_on_the_web` failed on `roguelike_sim` (2026-12-15): `inspect` printed the
player's `worn: 4626744929681409` for `worn: 1`. The inspector's `integer_at` read an `isize`
as an `i64` and a `usize` as a `u64`, which are their sizes on 64-bit systems and twice them
on the web's wasm32, so it read the field and the next one's bytes.

## Done

Each is read at its own type, `^isize` and `^usize`. `roguelike_sim` built with `dz build
--target web` and run under node prints its `expected.txt`.

## Where the code is

| What | Where |
|---|---|
| The reader | `examples/roguelike/game/src/inspect.dz`, `integer_at` |
| The test | `tests/run/roguelike_sim`, run on the web by `every_program_runs_on_the_web` |
