---
id: T-0653
title: The editor places the whole program on every keystroke when one function is #[no_heap]
milestone: M9
status: done
kind: bug
area: lsp
---

A keystroke in `examples/roguelike` took 155 ms (release, `keystroke` example, typing in
`main`), where it took 7.6 ms on 2026-12-06 (T-0428). 130 ms of it was placement. The editor
places nothing on a keystroke, only when a hover asks (T-0023), but `#[no_heap]` is checked
wherever the program is (D-0144), and the driver placed every body of the program, `std`'s
included, whenever any function was marked. The roguelike marked `draw_sparks` on 2026-12-13
(d514d155, T-0138), so every keystroke since placed about 700 bodies to check one. `dz
check` on a marked program did the same, once.

## Done (2026-12-14)

The check reads only the decisions of the bodies the marked ones may call.
`no_heap::reached` finds those with the check's own walk (`Cx::walk`), run without
placement: what placement decided changes what a body is said to allocate, never which
calls it makes, so the walk follows the same calls either way. The driver then places only
those (`place_partly`). `skipped_drops`' `whole`, the one thing a partial placement takes
on trust, decides only which drops are skipped, which the check does not read.

The roguelike's keystroke, release, median of 20, same machine and day:

| | Before | After |
|---|---|---|
| ownership lap (placement was in it) | 137.1 ms | 15.7 ms |
| wall | 155.5 ms | 33.8 ms |

What is left of the ownership lap is ownership itself (6.7 ms, 5 of it `RcWrites::of`, which
reads every body, T-0544) and the facts placement works out from every body before placing
any (`result_functions`, `staying_params`, `storing_params`, `owner_arenas`: about 6 ms).

`no_heap_in_the_editor_is_what_a_build_says` (`crates/dz_driver/tests/editor_caches.rs`)
holds the editor's `#[no_heap]` errors to a build's, which places every body, over every
`no_heap` program of `tests/errors` and `tests/run/no_heap`; with `reached` naming only the
marked bodies it fails.

| What | Where |
|---|---|
| The bodies the check reads | `crates/dz_flow/src/no_heap.rs`: `reached`, `Cx::walk` |
| Placing only those, where nothing else placed | `crates/dz_driver/src/lib.rs`: after the `placement` lap, `no_heap::any_marked` |
| What a keystroke costs | `crates/dz_driver/examples/keystroke.rs` |
| The test | `crates/dz_driver/tests/editor_caches.rs`: `no_heap_in_the_editor_is_what_a_build_says` |
