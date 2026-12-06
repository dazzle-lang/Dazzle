---
id: T-0330
title: "What D-0142's narrower clauses and the body-kills hint leave: recursion, the fewest edits, the walk kept, clause order"
milestone: M20
status: done
done: 2026-12-06
kind: deferral
area: ownership
---

Left 2026-11-30 by [T-0328](T-0328-lighter-kills-clauses-analyse-why-they.md) (D-0142, r183)
and [T-0320](T-0320-show-what-body-kills-where-its.md). None of these refuses valid code or
accepts invalid code: each is a help that is not offered, an edit larger than it need be, or
time spent twice. **None needs a decision from the user.**

**Rows 1, 2, 3, 4 and 6 were built on 2026-12-01** (`docs/log/r81-ties.md`, "T-0330"), and
row 5 was looked at the same day, in VS Code on Windows (T-0320 says what was seen). What is
left is row 7, which needs nothing until a program outside the repository meets it.

**Closed 2026-12-06** with row 7 not built. No program outside the repository has met it,
the agents' SDL2 and roguelike games included, and a `dz fix` option for a one-time move
from before r183 is a feature for one situation, which the user's rule of the same day
keeps out of `dz` until there is a real need. If one turns up, a new task names it and
points here.

| # | What is left | What happens today | What it would take |
|---|---|---|---|
| 1 | ~~A function that calls itself, straight or through others~~ | **Done 2026-12-01.** `Narrower::learn` walks a cycle to a fixed point: each function in it starts at "kills nothing" and is walked again until what it kills stops growing, at most `MAX_ROUNDS` times, then read at its clause | — |
| 2 | ~~A constructor, a trait implementation's method~~ | **Done 2026-12-01.** `Called` and `Signature` carry a `Which` (`Plain`, `Ctor(i)`, `Impl(i)`), so an implementation's method is told from an inherent one of the same name; `Narrower::called` names a callee by `call_signature`. A `virtual` or `override` method stays at its clause, as it must: a call may reach another body | — |
| 3 | ~~The offer narrows every function reached that says more than it kills~~ | **Done 2026-12-01.** `Narrower::offer` tries each function below the one called left at its clause, deepest first, and keeps it so where the calling body is no worse | — |
| 4 | ~~The walk is made again for every request for hints~~ | **Done 2026-12-01.** `BodyKillsCache`, kept by the server beside a `Weak` of the analysis it was walked in and dropped when that analysis is replaced; `ide::inlay_hints_with` takes it. Not timed again: the release-build numbers above were for a cold walk, which the first request still makes | — |
| 5 | ~~The hint has not been seen in VS Code~~ | **Done 2026-12-01.** All six of `world.dz`'s hints show after their `kills self`, `act`'s as `body kills 12 paths` with every path in its tip; scrolling stays smooth with a debug `dz`, with row 4's cache and without it. T-0320 says what was seen | — |
| 6 | ~~Where a `sends` is already written, the fix inserts `kills` after it~~ | **Done 2026-12-01.** `clause_goes_at` in `report.rs`: a new `kills` goes before a written `sends` or `lends`, a new `sends` before a written `lends` | — |
| 7 | A long clause written before r183 stays long | `dz fix` adds to a clause that already lists four paths and does not collapse it, so only new clauses and ones that reach four are written `kills self`. The repository's own were collapsed with `tools/clause_widen.py <dir> 4` | Nothing, unless programs outside the repository turn out to have them: then a `dz fix` option that collapses, since a tool in `tools/` is not shipped |

## Where the code is

| Piece | Where |
|---|---|
| What a body kills, following its calls (`Narrower`: `new`, `called`, `learn`, `assumed`, `read`, `offer`, `offer_all`, `keeping`) | `crates/dz_flow/src/ties/narrow.rs` |
| Which body a call runs (`Called`, `Which`; `Signature::which`, set in `body_signature` and `call_signature`) | `crates/dz_flow/src/ties/body.rs` |
| The hint asked for by the editor (`body_kills`, `body_kills_cached`, `BodyKillsCache`) | `crates/dz_flow/src/ties/narrow.rs`; `inlay_hints_with` and `body_kills_hints`, `crates/dz_lsp/src/ide.rs`; the cache kept in `Server::body_kills`, `crates/dz_lsp/src/lib.rs` |
| Where a fix writes a clause (`write`, `clause_goes_at`), and the collapse (`COLLAPSE_AT`) | `report`, `crates/dz_flow/src/ties/report.rs` |
| The tests that pin today's behaviour | `crates/dz/tests/fix.rs` (T-0328's three, and rows 1, 2, 3 and 6: `a_function_that_calls_itself_…`, `a_constructor_and_an_implementations_method_…`, `a_narrower_clause_is_offered_only_…`, `a_new_clause_goes_before_…`); `inlay_hints_show_what_a_body_kills_after_a_wider_clause` in `crates/dz_lsp/tests/ide.rs` (rows 1 and 4) |
