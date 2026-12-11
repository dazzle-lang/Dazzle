---
id: T-0560
title: A tuple part discarded with _ in a let was never dropped
milestone: M8
status: done
kind: bug
area: codegen
---

**Met on 2026-12-11** in the roguelike's save (T-0138): reading a game back took each `actor`
line apart with `let (_, rest) = actor_breed(line, …)`, which returns `(Rc<Breed>, String)`.
The sim under LeakSanitizer and `--track-memory` reported every `Rc<Breed>` of a world read
back as leaked: the discarded handle's count was never given back, so its breed was never freed.

**Why.** `dz_c` lowers `let (a, b) = e` by evaluating `e` into a temporary and declaring each
named part from it, with the part's drop at the end of its scope. A `_` part was skipped, and
nothing dropped it: a value of a type with a drop (a `String`, an `Rc`, a struct with `Drop`)
was lost without one, silently.

**Done 2026-12-11.** A `_` part of a tuple the statement owns is dropped with the statement's
temporaries, as the rest of a temporary is; a tuple reached through a reference
(`let (a, _) = list[i]`) is not the statement's, and nothing of it is dropped. `if let` and
`for` were checked and drop correctly. `tests/run/hazards_drops` prints `drop d1` after
`let (_, kept) = (res("d1"), res("d2"))` and before the next line.

## Where the code is

| Piece | Location |
|---|---|
| `let (a, b) = e` in C | `crates/dz_c/src/lower.rs`, `StmtKind::LetTuple` |
| The statement's drops | `crates/dz_c/src/lower.rs`, `stmt_drops`, `flush_stmt_drops` |
| The test | `tests/run/hazards_drops` (`discarded`) |
