---
id: T-0320
title: Show what a body kills where its kills clause promises more
milestone: M9
status: done
kind: feature
area: editor
---

Left from [D-0135](../decisions/D-0135-how-exact-kills-clause-must-be.md) (r174), which made a
`kills` clause the most a function may kill rather than exactly what it kills.

**Done 2026-11-30.** After a `kills` clause that says more than its body kills, the editor
shows what the body does kill: `kills self` then, as a hint, `body kills self.log@lines,
self.loot@items`. Up to three paths are spelt out; more are counted, `body kills 12 paths`,
with the list in the hint's tip, since an editor cuts a long hint short. It is a hint and
never a warning, and accepting it does nothing: one clause narrowed alone can be invalid
while the functions it calls still say more, which is the fix `DZ0413` offers where a
caller needs it (D-0142).

**What a body kills follows its calls.** Since D-0142 `dz fix` writes `kills self` from four
paths, so what a body kills read from its callees' clauses would mostly be `self` again.
The hint takes each function the body calls at what *its* body kills, all the way down, the
walk D-0142's offer already makes. On the roguelike it gives back exactly the long clauses
that were collapsed: `act`'s twelve paths, `descend`'s eleven.

**Not through `Analysis`.** The task expected flow to hand the driver a clause per body. It
is asked for instead, for the functions whose clause ends in the range the editor is
showing: the walk reads every body a function reaches, which `dz check` has no use for.
Measured on the roguelike, a release build, every function of the file at once: 115 ms for
`world.dz` (six hints, the whole-world functions), 18 ms for `combat.dz`, 39 ms for
`ai.dz`. If that shows in an editor, the next step is to keep the walk's results for as long
as the analysis they were made from.

**Not seen in VS Code** when it was built: that machine had no VS Code, and the answer was read
from `dz lsp` over its protocol: the position, the label, the tip, and no edit.

**Seen in VS Code on 2026-12-01** (T-0330 row 5), on Windows, with the extension deployed
from `editors/vscode` and the server a *debug* `dz`, the repository open as the workspace;
once without T-0330's rows 1 to 4 and once with them, the walk then kept between requests,
and the same both times. In the roguelike's `world.dz` all six hints show, each after its
`kills self`: `act` `body kills 12 paths`, `descend` and `ascend` 11, `leave_level` 9,
`build_level` and `enter_kept` 8. Where a `sends` follows the clause the hint sits between
them, `kills self body kills 8 paths sends hero to self`. `take_kept`, whose clause is what
its body kills, has none. Hovering a hint shows its tip with every path in full. The gap
before the hint is the thin one VS Code draws for `padding_left`, the same as the placement
hints after a call. Scrolling stayed smooth, even with the walk made again for every request:
each hint was already in place in a screenshot taken straight after the scroll. One quirk
that is VS Code's: its sticky-scroll header, which repeats the enclosing function's first
line, shows the hint where it ends the line (`act`, `descend`) but leaves it out where the
line goes on (`build_level`'s `sends …`).

## Where the code is

| Piece | Where |
|---|---|
| What each body kills where its clause says more (`body_kills`, `BodyKills`), on D-0142's walk (`Narrower::read`) | `crates/dz_flow/src/ties/narrow.rs` |
| The hint and its tip (`body_kills_hints`, `HintKind::BodyKills`, `Hint::tip`, `BODY_KILLS_SHOWN`) | `crates/dz_lsp/src/ide.rs` |
| How the editor is told: after the clause, a tooltip, no edit | `inlay_hints` in `crates/dz_lsp/src/lib.rs` |
| The hint where no clause is written, read off `DZ0415`'s fix | `clause_hints` in `crates/dz_lsp/src/ide.rs` |
| Tested | `inlay_hints_show_what_a_body_kills_after_a_wider_clause`, `crates/dz_lsp/tests/ide.rs` |

**What it is.** A clause may now say more than its body kills, `kills world` over a body that
only pushes to `world.log`. A reader of the signature learns what may die, not what does. The
editor could show the exact clause beside a wider one, as it shows the clause a body needs
where none is written, so a reader can see both.

**Why it matters.** D-0091's reason for exactness was in part that the editor's hint stays
truthful; this is what keeps that once a clause may be a promise.

**What it would take.** Flow returns only diagnostics, so the exact clause per body has to
reach `Analysis` (a map from body to the clause `report` would write), then `clause_hints`
shows it where the written clause covers more. A clause wider than the body is no error and
must not become a warning: a wide `pub` clause is meant.
