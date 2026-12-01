---
id: T-0330
title: "What D-0142's narrower clauses and the body-kills hint leave: recursion, the fewest edits, the walk kept, clause order"
milestone: M20
status: open
kind: deferral
area: ownership
---

Left 2026-11-30 by [T-0328](T-0328-lighter-kills-clauses-analyse-why-they.md) (D-0142, r183)
and [T-0320](T-0320-show-what-body-kills-where-its.md). None of these refuses valid code or
accepts invalid code: each is a help that is not offered, an edit larger than it need be, or
time spent twice. **None needs a decision from the user.** Take a row when a program meets
it; row 5 is the one to do first, on a machine that has VS Code.

| # | What is left | What happens today | What it would take |
|---|---|---|---|
| 1 | A function that calls itself, straight or through others | It is read at its clause, so where its clause is `kills self` no narrower one is offered to a caller, and the hint is not shown | In `Narrower::learn`, a fixed point over the cycle: start each function in it at "kills nothing", walk them until what they kill stops growing |
| 2 | A constructor, a trait implementation's method, a `virtual` or `override` method | Read at their clauses, as a trait's own method and a C function must be. A constructor and an implementation's method do have one body a call runs | `Narrower::new` indexes only `BodyOwner::Fn` and `Method`; add `Ctor` and `ImplMethod`, and tell an implementation's method from an inherent one of the same name, which `called` now leaves alone |
| 3 | The offer narrows every function reached that says more than it kills | Correct, and more edits than the use needs: a function below that says `kills self` but never touches the memory in question only has to stop naming it | Try the offer with each function left at its clause in turn, and keep the edit only where leaving it makes the use an error again |
| 4 | The walk is made again for every request for hints | 115 ms for all of the roguelike's `world.dz` in a release build, 18 and 39 ms for `combat.dz` and `ai.dz` | Keep `Narrower`'s `known` beside the `Analysis` it was made from, in the language server, and drop it with that analysis |
| 5 | The hint has not been seen in VS Code | It was read from `dz lsp` over the protocol only: the machine had no VS Code | `cd editors/vscode && npm install && npm run deploy`, open `examples/roguelike`, look at `world.dz`: the hint after `kills self`, its tip on hover, that a hint of 12 paths reads as `body kills 12 paths`, and that scrolling stays smooth. Write what is seen in T-0320 |
| 6 | Where a `sends` is already written, the fix inserts `kills` after it | `fn add(&mut self, line: String) sends line to self kills self@lines`. Valid, since the clauses come in any order (§20), but every clause in `std` and the examples is written `kills … sends …` | In `report`'s `write`, insert before the `sends` or `lends` clause where one is written (`sig.sends_span`, `sig.lends_span`), not before the body's `{` |
| 7 | A long clause written before r183 stays long | `dz fix` adds to a clause that already lists four paths and does not collapse it, so only new clauses and ones that reach four are written `kills self`. The repository's own were collapsed with `tools/clause_widen.py <dir> 4` | Nothing, unless programs outside the repository turn out to have them: then a `dz fix` option that collapses, since a tool in `tools/` is not shipped |

## Where the code is

| Piece | Where |
|---|---|
| What a body kills, following its calls (`Narrower`: `new`, `called`, `learn`, `read`, `offer`) | `crates/dz_flow/src/ties/narrow.rs` |
| The hint asked for by the editor (`body_kills`) | `crates/dz_flow/src/ties/narrow.rs`; `body_kills_hints`, `crates/dz_lsp/src/ide.rs` |
| Where a fix writes a clause (`write`), and the collapse (`COLLAPSE_AT`) | `report`, `crates/dz_flow/src/ties/report.rs` |
| The tests that pin today's behaviour | `crates/dz/tests/fix.rs` (three, named in T-0328), `inlay_hints_show_what_a_body_kills_after_a_wider_clause` in `crates/dz_lsp/tests/ide.rs` |
