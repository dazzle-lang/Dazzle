---
id: T-0504
title: Breakout in a browser
milestone: M18
status: open
kind: feature
area: examples
---

**In the 0.5 plan** (set by the user on 2026-12-09): **M18's criterion** (spec §19).

**What it is.** `examples/breakout` runs in a browser, built by `dz build --target web` from
the same source that runs on the desktop, with raylib built for the web (`PLATFORM_WEB`,
OpenGL ES 2 through WebGL) by the recipe's `target.web` table.

**Why it matters.** It is the proof that a Dazzle game reaches a player through a link, and
the first program with a window, input and drawing to run on the web target. The run corpus
([T-0502](T-0502-run-corpus-built-for-web-run.md)) checks the language there; this checks a
game.

**What it would take.** The target ([T-0499](T-0499-targets-dz-build-target-web-capabilities.md)),
the build ([T-0501](T-0501-building-for-web-through-emscripten.md)) and the frame loop as the
user settles it ([T-0500](T-0500-game-frame-loop-in-browser-which.md)); raylib's web build in
the example's recipe; the game's `while !WindowShouldClose()` loop in whatever form T-0500
chooses, the change to the source kept as small as that allows. Checked by eye in a browser
and, if it can be done without a browser in CI, by `tests/run/breakout_sim` built for the web.
A copy on the website that a reader can play is the user's call when it works.

**Where the code is**

| Piece | Where |
|---|---|
| The game, and its raylib recipe | `examples/breakout/` (`dazzle.toml`, `src/main.dz`, `game/`) |
| Its rules played headless | `tests/run/breakout_sim/` |
