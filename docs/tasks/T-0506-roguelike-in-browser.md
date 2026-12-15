---
id: T-0506
title: The roguelike in a browser
milestone: M18
status: open
kind: feature
area: examples
---

**In the 0.5 plan** (set by the user on 2026-12-09, "Breakout, then the roguelike"): the
proof that a program of ten thousand lines runs on the web, after breakout
([T-0504](T-0504-breakout-in-browser.md)) and once the game is finished
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)).

**What it is.** `examples/roguelike` built with `dz build --target web` and played in a page:
its window, its data, its saves, and the games it watches side by side.

**Why it matters.** Breakout is a few hundred lines. The roguelike uses what breakout does
not: closures, `Rc`, regions over a long run, the console, data read from files, saves, and a
`parallel for`. If they all hold on a 32-bit `usize` in a browser, the web target is real.

**What it would take.** Its frame loop in the form [T-0500](T-0500-game-frame-loop-in-browser-which.md)
settles; its data and saves through [T-0505](T-0505-files-saves-on-web-preloaded-file.md) (or
its data by `#load`); its parallel games as [T-0503](T-0503-threads-on-web.md) settles;
`roguelike_frames`' frame loop built for the web and its memory measured there, as
`tools/bench_regions.py` measures it on the desktop.

**Needs threads (found 2026-12-15).** The game's hall of fame is kept by a thread of its own
(`game/src/fame.dz`'s `Keeper`), so on the web it stops at the first `spawn` with "a web
build has no threads yet" (T-0659) until T-0503, or until the game keeps it another way
under `#if OS_WEB`.

**Where the code is**

| Piece | Where |
|---|---|
| The game | `examples/roguelike/` (`src/main.dz`, the window; `game/src/`, the rules) |
| Its frame loop without a window | `tests/bench_programs/roguelike_frames/` |
