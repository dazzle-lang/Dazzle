---
id: T-0674
title: A web build is a folder to upload as it is: index.html, a page of dz's own
milestone: M18
status: done
kind: feature
area: build
---

A web build should be a folder to upload as it is: the user asked (2026-12-15) whether
`dz build --target web` makes something to put on itch.io unchanged. It did not quite. The
page was `<name>.html`, where a host such as itch.io opens `index.html`, and it was
Emscripten's own page, its test page: a logo, a spinner, a log box under the canvas and a
fullscreen button.

## Done (2026-12-15)

`dz build --target web` writes `build/web/index.html`, a page of `dz`'s own, beside the
program's `<name>.js` and `.wasm`, so the folder, zipped, is what itch.io takes.

- **The page** (`crates/dz/src/web_page.html`) is the canvas and nothing else: centred on
  black, scaled down to fit the window, the program's name as its title. What the program
  writes to its error stream goes to the console; if the program stops, a box over the canvas
  shows the stream's last lines, so a panic's message and stack are seen without the
  console. It is written only when it differs, so a rebuild that changes nothing leaves the
  folder alone; the `<name>.html` an older build left is removed.
- **Linked to the script:** `emcc` now writes `<name>.js` rather than a page, and `dz`
  writes the page around it. `built` names `index.html`.
- **`dz run --target web`** opens `http://127.0.0.1:<port>/`, which serves `index.html`, the
  address a host's has.
- **Checked in Firefox:** breakout, served without the isolation headers, plays (the paddle
  moves, Space launches the ball); the roguelike, served isolated, opens on its title, and
  served without, shows the threads check's message; `tests/run/assert` built for the web
  shows "The program stopped." with the panic and its stack.
- **Tests:** `every_web_example_builds_for_the_web` checks for `index.html`; the web corpus
  finds the program as the `.js` beside the page; the server's tests serve `/` as
  `index.html`. All of `cargo test -p dz --test run web -- --include-ignored` (five tests,
  the corpus under Node among them) and the server's unit tests pass.

**Not done:** the macOS libclang branch's `release.py smoke --web` (`claude/modest-leavitt-9fed1b`, not merged yet) finds the
script from the page's name, `.html` to `.js`, which is now `index.js`; when it is merged,
it takes the `.js` beside the page, as `web_run` does. Not tried on itch.io itself.

## Where the code is

| What | Where |
|---|---|
| The page | `crates/dz/src/web_page.html` |
| Writing it, and the link to `<name>.js` | `crates/dz/src/cbuild.rs`, `web_page`, and `build`'s `exe` |
| `/` is `index.html`; the address opened | `crates/dz/src/web.rs`, `file_for`, `serve` |
| Tests | `crates/dz/tests/run.rs`, `web_run`, `every_web_example_builds_for_the_web` |
