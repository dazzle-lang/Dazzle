---
id: T-0467
title: dz fix writes clauses too wide: an in read off a callee with none yet, and into's first tie over its narrowest
milestone: M12
status: done
kind: bug
area: ownership
---

**What was wrong.** Reported by the user on 2026-12-07: `dz fix`'s clauses often had to be
narrowed by hand. Two causes, both in what the fix chose, not in the rules (D-0155):

- **An `in` read off a callee that says none yet.** `fn player_of(w: &World) -> &Player {
  return w.player_ref() }`, with `player_ref` saying no `in` either: in the same pass,
  `player_ref` was given `in self.player`, but `player_of` was read against `player_ref`
  as it stood, anywhere in `self`, and given `in w@*`, as certain. `dz fix` writes no clause
  over one already there, so the wide one stayed. A program fixed whole for the first time,
  every accessor at once, had `@*` on every function returning through one.
- **`into @t` named the first tie declared that covers the field.** With `tie @both = m_a,
  m_b` before `tie @a = m_a`, `a` kept in `m_a` was given `into @both`.

**Built** (2026-12-07). The body analysis records the callees with no `in` whose results a
body returns (`returned_unsaid`, from the `unsaid` a view already carries for T-0308's
help). `report_missing_in` gives such a function no fix in that pass, with a note naming the
callee; `dz fix`'s next pass, the callee's clause written, gives the narrow one. A function
returning its own result through itself is not held back, or it would wait for ever. `into`
takes the covering tie with the fewest paths, then one naming the field itself over one
going on into it, then the first declared.

**Left.** `return &w.secret().hp`, where `secret()` says `in self@secret`, is still given
`in w@*`: the place goes on past a tie, which `narrowest_in` does not spell. A mutual
recursion through two functions with no `in` holds both back for good: each is left with
its help, and no fix.

## Where the code is

| What | Where |
|---|---|
| The callees with no `in` a body returns from | `crates/dz_flow/src/ties/body.rs`, `BodyAnalysis::returned_unsaid`, filled beside `returned_anywhere` |
| A result's clause held back for them | `crates/dz_flow/src/ties/report.rs`, `report_missing_in` |
| The tie `into` names | `crates/dz_flow/src/ties/report.rs`, `report_kept`, `plan` |
| `dz fix`'s passes, run until one applies nothing | `crates/dz/src/main.rs`, `cmd_fix` |
| The tests | `crates/dz/tests/fix.rs`, `into_names_the_narrowest_tie_that_covers_the_field`, `a_result_through_a_method_waits_for_the_methods_in` |
