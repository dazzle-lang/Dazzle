---
id: T-0500
title: A game's frame loop in a browser, which cannot block
milestone: M18
status: done
kind: design
area: std
---

**In the 0.5 plan** (set by the user on 2026-12-09). This is the open question spec §19's M18
row names, and it is the user's call before breakout can run in a page.

**What it is.** Every game in the repository is written as a loop that owns the thread:

```dz
fn main() {
    rl::InitWindow(800, 450, "breakout")
    while !rl::WindowShouldClose() {
        update(&mut game)
        draw(&game)
    }
}
```

A browser runs a page's code on its one main thread and draws only when that code returns.
A loop that never returns hangs the tab. The browser's way is a function it calls once a
frame (`requestAnimationFrame`, which Emscripten offers as `emscripten_set_main_loop`).

**Why it matters.** It decides whether a desktop game builds for the web unchanged, which is
M18's criterion ("from the same source that runs on the desktop"), and how every game written
after it is shaped. `Time::sleep` meets the same wall: it cannot block a page.

**The options, for the user:**

1. **Asyncify.** Emscripten rewrites the program so a blocking call returns to the browser and
   resumes later. The loop stays as it is and no game changes. The cost is in code size (often
   much larger) and speed (every function that can reach a yield is instrumented), and it
   interacts with threads ([T-0503](T-0503-threads-on-web.md)).
2. **A frame callback, driven by `std`.** A game hands `std` the state and a `frame` function,
   and `std` runs it as a desktop loop or as the browser's callback. One shape everywhere, at
   the cost of how every game is written, and the state lives somewhere the callback reaches,
   which ties and placement must follow.
3. **Both:** the callback form as the way to write a game that runs anywhere, and Asyncify as
   a build option, so an existing loop runs on the web while it is ported.

Which it is decides whether this is a language or `std` change (a §21 row if the spelling of a
program changes) or only build work.

## The options, written up for the user (2026-12-09)

Option 2 as first written has `std` own the loop, which the user ruled out for every kind of
program on 2026-12-06 ("makes no sense for the language to know about frames", T-0065): `dz`
and `std` stay out of frames and game loops. So it is written below as the program's own
code, which is how raylib's and SDL's own web examples do it.

**A. Asyncify, for every web build.** The game's `while` loop stays as it is. Emscripten
rewrites the program so that a call which must wait returns to the browser and later resumes
where it was. Something in the loop must make that call each frame: raylib's
`WindowShouldClose` does it on the web when built with Asyncify (it sleeps 16 ms there), so
breakout would run unchanged; a game on another library yields through `Time::sleep`, which
on the web becomes `emscripten_sleep`.

- For: M18's criterion as written, "from the same source that runs on the desktop"; nothing
  changes in the language, `std`'s API or any game; a desktop game is on the web the day it
  builds.
- Against: the program gets larger and slower, since every function that can reach a yield
  is rewritten to save and restore its locals. Emscripten's documentation puts it at roughly
  half again the code size and a comparable slowdown on the paths it touches, less when the
  build lists which functions can yield. Its fit with threads on the web (T-0503) is to be
  checked. A newer browser feature, JSPI, does the same without rewriting the program;
  whether every browser has it yet is to be checked before relying on it.
- What it costs to build: a flag in T-0501's `emcc` line, and `Time::sleep` on the web.

**B. The program's own callback, under `#if OS_WEB`.** The game keeps its desktop loop, and
beside it, for the web, hands the browser a function to call once a frame, through
Emscripten's `emscripten_set_main_loop_arg`, read from `emscripten.h` as any C header is:

```dz
fn main() {
    let mut game = Game()
    rl::InitWindow(800, 450, "breakout")
    #if OS_WEB {
        em::emscripten_set_main_loop_arg(frame, &mut game, 0, true)
    } #else {
        while !rl::WindowShouldClose() {
            frame(&mut game)
        }
    }
}
```

- For: no cost in size or speed; nothing in `dz` or `std` knows about frames; it is the
  pattern every C game on the web uses.
- Against: every game written for the web is written twice in `main`, and a desktop game
  does not run on the web until someone adds it. Its state must outlive `main`, since the
  browser calls `frame` after `main` has returned (`emscripten_set_main_loop_arg`'s last
  argument, `true`, makes `main` not return, which keeps `game` alive; to be checked against
  how Dazzle's drops run). A Dazzle function handed to C as a callback with a `^mut void`
  argument must be something the language allows; what that takes is to be checked.
- What it costs to build: maybe nothing in the compiler; examples and a page in the docs.

**C. Both.** Asyncify on by default for `--target web`, so every desktop game runs there
unchanged, and B as the way a game that cares about size or speed avoids it, with a build
option (`[build]` in the manifest) to turn Asyncify off for such a game.

**Recommendation: C.** It meets M18's criterion with no change to any game, keeps `dz` and
`std` free of frames, and leaves the faster shape to the games that need it. Breakout in a
browser (T-0504) measures both, size and frame time, which decides whether Asyncify should
stay the default.

## Decided by the user (2026-12-09)

**Both, and Asyncify is the default** ("No, have both, the default is asyncify"): a desktop
game builds for the web unchanged, its blocking loop and all; a game may instead hand the
browser its frame function under `#if OS_WEB` (option B) and turn Asyncify off in its
manifest, for the size and speed back.

**The profiler says what Asyncify costs** (T-0442), in the build that has it, rather than by
building without it to compare: "the profiler would say that asincify is using 1ms per
frame", so a developer knows what removing it would gain before doing the work. How it
measures that is T-0442's.

## The switch's spelling, decided by the user (2026-12-15)

Asyncify is turned off in `[build.target.web]`, beside the `cc` and `cxx` that already
change per platform there: `asyncify = false`, the root's counts. A game that sets it hands
the browser its frame function under `#if OS_WEB`. A `dazzle.toml` key, so §3.1 and a §21
row when it is built.

## Done (2026-12-15)

Both forms build. Asyncify is on for every web build by default, so breakout's loop runs
unchanged (T-0504); `asyncify = false` in `[build.target.web]` leaves it out of the link, for a
game that hands the browser its frame under `#if OS_WEB` (spec §3.1, §16.5, r282). Measured
on a small debug program, which a test holds: 870 KB of WebAssembly with Asyncify, 691 KB
without, a fifth less. A frame's time with and without is not measured here: no game in the
repository hands the browser its frame yet, and the profiler's figure for what Asyncify costs
per frame is T-0442's. On the way: a manifest with `[build.target.<os>]` and no `[build]` of
its own had that table ignored, its `cc` and `cxx` too; it is read now.

| What | Where |
|---|---|
| The key | `crates/dz_project/src/lib.rs` (`BuildConfig::asyncify`, read beside `cc` and `cxx`) |
| The link without it | `crates/dz/src/cbuild.rs` (`web_link_flags`) |
| Tests | `crates/dz/tests/run.rs`: `asyncify_is_true_or_false`, `a_web_build_without_asyncify_is_smaller` (the web job) |
| The spec | `docs/spec/03-projects-modules-and-imports.md` (the manifest), `docs/spec/16-code-generation.md` ("The web") |

