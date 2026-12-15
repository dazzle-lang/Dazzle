---
id: T-0504
title: Breakout in a browser
milestone: M18
status: done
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

## Done (2026-12-15)

`dz run --target web examples/breakout` opens the game in Firefox, and it plays: the paddle
follows the arrow keys, Space launches the ball, bricks break and the score counts. Its Dazzle
source is the desktop's, `while !WindowShouldClose()` loop and all, which Asyncify (T-0500's
default) lets the browser draw between frames: raylib's `PLATFORM_WEB` yields in
`WindowShouldClose`. Only the recipe changed, because a `target.<os>` table adds to the base
and never takes away: the base builds raylib's six portable sources; each desktop's table
adds `rglfw.c`, GLFW's headers, `PLATFORM_DESKTOP` and OpenGL 3.3; the web's adds
`PLATFORM_WEB`, OpenGL ES 2 and `link_libs = ["glfw3"]`, Emscripten's own GLFW 3. The
desktop build still runs. `tests/run/breakout_sim`, built for the web and run by Node,
prints what it prints on the desktop; T-0502 runs it in CI. Size and frame time with and
without Asyncify, which T-0500 wanted measured here, are not yet: a game that hands the
browser its own frame needs Asyncify's off-switch first. A copy on the website is the user's
call.

**Where the code is**

| Piece | Where |
|---|---|
| The game, and its raylib recipe | `examples/breakout/` (`dazzle.toml`, `src/main.dz`, `game/`) |
| Its rules played headless | `tests/run/breakout_sim/` |
