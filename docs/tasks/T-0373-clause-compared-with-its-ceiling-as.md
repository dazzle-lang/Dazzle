---
id: T-0373
title: "DZ0909 and DZ0573 say a base or trait method may say kills self"
milestone: M22
status: done
kind: feature
area: ownership
---

**Done 2026-12-07.** When an override's or an implementation's `kills` is refused, the help
adds that the base (or the trait's method) may say `kills self`, when everything the refused
clause kills is in `self` and the base does not already say it. Where either side names a
struct's own tie (`self@things`), it adds that a clause is matched as written, so the tie is
spelt as the base spells it. `dz explain DZ0909` says both.
`tests/errors/override_kills_tie_spelt_differently.dz` is the named-tie case, still refused.

**Decided, 2026-12-05, by the user: no expansion.** A base whose overrides need room says so
in its own clause, `kills self` (D-0135: a clause is the most a function may kill), and an
override within it is accepted whatever it names. A clause spelt differently from a narrower
base's stays refused, as now. What is left to build: DZ0909's and DZ0573's help, when a
clause is refused, also say that the base (or the trait's method) may say `kills self`, and
that a clause spelt as the base spells it is compared as written. The expansion below is not
built.

**What is missing (found 2026-12-05, building T-0238).** An override's clauses are held to
its base's (DZ0909), and an implementation's to its trait's (DZ0573), by comparing them as
written. A base that declares `tie @things = m_things@items` and says `kills self@things`
refuses an override saying `kills self.m_things@items`, though the two name the same
memory, and the reverse is refused too. The refusal is on the safe side, and only a private
method can name the field, so the workaround is to spell the clause as the base does.

**What it would take.** Expand each side's named ties to the places they stand for before
`kills_within`, `results_within` and `sends_within` compare them, as the ties check does
when it reads a call. One `tests/flow` case each way that is accepted after, and the
`tests/errors` cases of T-0238 still refused.

## Where the code is

| What | Where |
|---|---|
| The comparison, for traits and overrides, and its help | `clauses_within` in `crates/dz_check/src/check.rs` |
| A named tie's places | `tie_keys` in `crates/dz_check/src/lib.rs`; `key_at` in `crates/dz_check/src/ties.rs` |
| The refusals it must keep | `tests/errors/override_*_than_base.dz`, `override_kills_tie_spelt_differently.dz` |
| What `dz explain` says | `crates/dz_diag/explain/check.md`, `## DZ0909` |
