---
id: T-0333
title: dz fmt kept a long array on one line when an element spanned lines
milestone: M20
status: done
kind: bug
area: tooling
---

**Done 2026-12-01.** Met adding the game-over screen to the roguelike (T-0138): an array
of four lines of text, the last a `format!` with an `if` in it, was laid on one line of 250
columns by `dz fmt`, past `max_width`, with the `if` breaking after it.

T-0308 row 8 made an array past the width break one element to a line, and kept it inline
whenever an element spanned lines, whatever the width. Such an array is now judged by the
line it starts on: inline while that line fits, one element to a line past it. In the
repository only the roguelike's window formats differently; an array whose element spans
lines and fits, `[1, if a { … }]`, is unchanged.

The width counts the array and the indent, not what comes before the `[` on its line (`let
lines = `), as it already did for an array on one line, so an array can still end a few
columns past the width. That is the same for a struct literal, and left as it is.

## Where the code is

| Piece | Where |
|---|---|
| An array literal laid out: inline, or one element to a line | `array_lit`, `crates/dz_fmt/src/lib.rs` |
| The test | `an_array_with_an_element_over_several_lines_breaks_past_the_width`, `crates/dz_fmt/tests/fmt.rs` |
