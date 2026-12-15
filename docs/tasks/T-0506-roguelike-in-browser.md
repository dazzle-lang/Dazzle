---
id: T-0506
title: The roguelike in a browser
milestone: M18
status: done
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

## Done (2026-12-16)

**It plays in a browser**, checked by hand in Firefox 2026-12-16, served isolated across
origins: the title and its hall of fame, a game played, a save taken up again after the page
was reloaded, the autopilot holding Tab through a whole game (escaped, 2702 turns), the hall of
fame there again after a reload, and the eight games watched at once, on Web Workers. Its data
was already compiled in with `#load`, so it preloads nothing.

What it took:

- **A raylib recipe for the web**, as breakout's (`[cpp.libs.raylib.target.web]`, the desktop's
  GLFW and OpenGL 3.3 moved into each desktop's table).
- **Its keys, the same on every system** (the user's call, 2026-12-16): a browser keeps the
  function keys for itself, and F5, the save, reloaded the page. Save, load and the fields over
  the map are now `s`, `r` and `v`, read only in play so a line typed into the console saves
  nothing; F5, F9 and F3 are gone. `dz` takes no key from the browser.
- **What a thread writes is kept** (a fix to T-0505): the hall of fame is written by `Keeper`'s
  thread, a Web Worker, where `web_saves.js`'s functions found neither the page's files nor
  its IndexedDB, and so kept nothing. They now run on the main thread whichever thread calls
  them (`__proxy: 'sync'`), and `tests/web/saves` writes its count from a thread, which fails
  without it.

**Measured**, `roguelike_frames` at its default inputs, `--release`, its peak the size of its
WebAssembly memory at exit (under Node 26, Emscripten 7.0.5), and on Linux with clang:

| | Regions off | Regions on |
|---|---|---|
| Web | 11.86 s, 19.3 MiB | 6.07 s, 23.1 MiB |
| Desktop | 3.98 s, 12.6 MiB | 4.11 s, 11.9 MiB |

The same checksum in all four. On the web regions added 20% to the peak, past the user's cap
for memory bought with speed: T-0673. (That they halved the time was wrong: measured again
for T-0673, the web's time is the same with regions and without, and the peak a size the
memory grows in steps of a fifth, so the 20% was one step. T-0673 has the measurement.)

**Tested.** `every_web_example_builds_for_the_web` (CI's `web` job) builds breakout and the
roguelike for the web; `roguelike_sim`, its rules without a window, runs in the web corpus
since T-0503. What a page does with its window is checked by hand only.

**Where the code is**

| Piece | Where |
|---|---|
| The game | `examples/roguelike/` (`src/main.dz`, the window; `game/src/`, the rules) |
| Its frame loop without a window | `tests/bench_programs/roguelike_frames/` |
| Its web recipe and keys | `examples/roguelike/dazzle.toml`, `src/main.dz` (`Screen::Playing`) |
| What a thread writes, kept | `crates/dz/src/web_saves.js` (`__proxy`), `tests/web/saves/` |
| The build test | `crates/dz/tests/run.rs` (`every_web_example_builds_for_the_web`) |
