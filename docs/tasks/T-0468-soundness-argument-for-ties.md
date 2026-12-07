---
id: T-0468
title: A soundness argument for ties
milestone: M12
status: done
kind: feature
area: ownership
---

Write down why ties are sound: what a program the checker accepts is promised, which rules
that promise rests on, and what is trusted rather than checked, so a rule changed later is
held to the reason it exists. The user's request of 2026-12-07, after asking for a verdict on
the language.

Done in `docs/soundness-ties.md`: a model of places, views and the events that kill memory;
four lemmas (reach, clauses cover effects, separation at the call, the walk
over-approximates); the trusted base; threads reduced to the single-threaded case; and what
would make it stronger (an executable oracle, a mechanised core).

It found one hole, T-0469: a static a body reads by name is a root the one-argument rule
does not keep apart from the arguments.

## Where the code is

| What | Where |
|---|---|
| The argument | `docs/soundness-ties.md` |
| The tie analysis it is about | `crates/dz_flow/src/ties.rs` (places, paths), `crates/dz_flow/src/ties/body.rs` (the walk, joins, loops, calls), `crates/dz_flow/src/ties/narrow.rs` (what a body kills), `crates/dz_flow/src/ties/report.rs` (diagnostics, `DZ0436`) |
