---
id: T-0065
title: Checking a game without looking at it
milestone: M20
status: done
done: 2026-12-06
kind: feature
area: llm-tooling
---

**A model cannot see a game's window**, so it cannot tell whether "move the player left"
worked by running it. The answer is a way of writing the game, documented where an agent
reads before it writes one; `dz` and the language do not change.

**Decided (2026-12-06, the user's call): `dz` and `std` know nothing of frames.** This task
first proposed `dz run --frames N`, exiting after N frames. `dz` cannot count frames: the
loop is the program's own (`while !rl::WindowShouldClose()`), so the flag would have needed
a `std` call every game loop makes. The user turned that down: it makes no sense for the
language to know about frames. A game that should stop by itself reads its own argument or
environment variable with what `std` has (`Process::args()`, `Process::env()`) and stops.

**What it takes (docs, and a fixture if one helps).** Write the pattern into
`docs/agents/write-a-program.md`, after "A window and drawing: raylib", and into the
primer only if it stays a line or two:

1. **The rules in a module of their own, with no window.** `examples/breakout/game` holds
   Breakout's rules and nothing of raylib; `examples/breakout` draws them, and
   `tests/run/breakout_sim` plays them headless with an autopilot and prints what must hold
   for any run (the ball stays on the field, the score is the bricks broken, lives only go
   down, the game ends). An update takes the input as a value (`Input{ left, right, launch
   }`) and a time step, so a check drives it with no keyboard.
2. **Checks as tests.** "Move the player left" is a `#[test]` in the rules module: build a
   game, update it with `left` held for some steps, assert where the paddle is. `dz test`
   runs it with no window.
3. **A run that stops itself**, for checking the real program starts and draws without
   failing: the game reads, say, `--frames 120` from `Process::args()`, counts its own
   loop, and returns from `main`. Show the few lines; they are the program's, not `dz`'s.

The example's code is the program in point 1 as it is; point 3 needs a complete program
on the page, so check it with `dz run` as the page's rules say.

**Open, and the user's call: state snapshots.** The first version also wanted snapshot
tests "built on the M11 reflection JSON writer", comparing a game's state against a stored
copy. There is no such writer in `std`: spec §13's `write_json` is an example on the page.
Either `std` gains a JSON writer over reflection and `dz test` stores and updates snapshot
files (new API, a §21 row), or a test prints the state it cares about and compares text, as
`breakout_sim`'s `expected.txt` already does, which needs nothing new. Points 1 to 3 do not
wait for this.

**Done (2026-12-06).** `docs/agents/write-a-program.md` has "Checking a game you cannot see",
after the raylib section: the rules in a module with no window, checks as `#[test]`s of
them, and a game that reads `--frames N` from `Process::args()` and stops itself, a complete
program built and run here (120 frames on raylib, then it exits). `examples/breakout/game`
gained the two tests the section's point 2 is taken from, so the example shows the pattern.
The primer is left as it is: the pattern is more than a line or two.

**State snapshots are not built.** By the user's rule of the same day, nothing goes into
`dz` or `std` for one kind of program: a test that prints the state it cares about and
compares the text, as `tests/run/breakout_sim` does, covers it with what exists, and the
guide says so.

## Where the code is

| What | Where |
|---|---|
| The rules with no window | `examples/breakout/game/` |
| Played headless | `tests/run/breakout_sim/src/main.dz`, `expected.txt` |
| The agent's guide | `docs/agents/write-a-program.md`, "Checking a game you cannot see" |
| The rules' tests | `examples/breakout/game/src/game_test.dz` |
| Arguments and environment | `Process::args`, `Process::env`, `crates/dz_project/src/std/io/process.dz` |
