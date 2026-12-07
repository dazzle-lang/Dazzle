---
id: T-0463
title: A reference or view-struct result must say in, and dz fix writes the narrowest
milestone: M12
status: done
kind: feature
area: ownership
---

**What it is.** D-0155 point 2 and 4, settled by the user on 2026-12-07; T-0460's file
holds the whole design, rules 2 and 5. Every function whose result is a reference, a view,
or a view struct says `in`. Leaving it out is an error, a new code in `dz_diag`'s ownership
range, and `dz fix` writes the **narrowest** clause the body gives: `return &mut w.hero`
gives `in w.hero`, `return &w.hero.pack[0]` gives `in w.hero.pack@items`, a body returning
from two places gives `in (w.hero, w.villain)`, and four or more places under one parameter
give the parameter, as `kills` does. A trait method has no body: `dz fix` writes `in
self@*` there.

**Why it matters.** With no `in`, a result is anywhere in its one view input, so a change
made through it ends every view of that input, itself included. Since T-0460 a written
`in` is exact, so a missing one is the only way left to that old, coarse reading.

**The migration.** Counted 2026-12-07: `std` had 19 reference results with no `in`, the
examples 3. Since T-0460, `std`'s trait methods say `in self@*`, and its allocators `in
(self@*, p@*)`. Run `dz fix` over `std`, the examples, `tests/` and the site's programs, and
read its diff: where it writes a place a caller cannot name (a private field), it writes
the tie that holds it, or `self@*`.

**Built** (r228, 2026-12-07). `DZ0439` refuses a result with no `in`: the checker for a
method with no body (fix `in self@*`), the ownership check for a body, with the narrowest
clause as a certain fix, checked to bind back to the place it names. `std`, the examples,
`tests/`, the explain pages, the primer, the spec and the site say their clauses. Left as
they were: an `extern fn`, which is C's and has no body to read, and a function type,
`fn(a: &T) -> &T`, whose result with no `in` is still anywhere in its one view input (spec
§6.7). D-0155 says "every result"; whether a function type must say it too is the user's
call, not asked yet.

**Done when** a result with no `in` is refused with a fix that, applied, checks; `std`, the
examples and the test corpora carry their clauses; and spec §6.7's "With no `in`" paragraph
says the rule (a §21 row).

## Where the code is

| What | Where |
|---|---|
| A body's result with no `in`, refused, and its narrowest clause | `crates/dz_flow/src/ties/report.rs`, `report_missing_in`, `narrowest_in` |
| A method with no body and no `in`, refused | `crates/dz_check/src/ties.rs`, `untied_result` |
| Where a body's returns are, `@*` included | `crates/dz_flow/src/ties/body.rs`, `BodyAnalysis::returned`, `returned_anywhere` |
| A result with no `in` (an `extern fn`, a function type), read as anywhere in its one view input | `crates/dz_flow/src/ties.rs`, `effects` (`ReturnTie::Elided`) |
| The clause offered where a use fails | `crates/dz_flow/src/ties/report.rs`, `narrower_in` |
| What a body returns, gathered | `crates/dz_flow/src/ties/body.rs`, `result.actual` (`minimal`) |
| Fixes `dz fix` applies | `crates/dz/src/fix.rs` |
| `@*` and where it is refused | `crates/dz_check/src/ties.rs`, `ends_anywhere`, `anywhere_misplaced` (DZ0914) |
