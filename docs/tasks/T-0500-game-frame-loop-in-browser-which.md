---
id: T-0500
title: A game's frame loop in a browser, which cannot block
milestone: M18
status: open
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

**Where the code is**

| Piece | Where |
|---|---|
| The games written as a blocking loop | `examples/breakout/src/main.dz`, `examples/roguelike/src/main.dz` |
| `Time::sleep` | `crates/dz_project/src/std/time/` |
