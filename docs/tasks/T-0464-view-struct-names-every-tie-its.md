---
id: T-0464
title: A view struct names every tie, and its constructor fills each with into @t
milestone: M12
status: done
kind: feature
area: ownership
---

**What it is.** D-0155 point 5, settled by the user on 2026-12-07; T-0460's file holds the
design and its examples, rules 3 and 6. A view struct declares a tie for each thing it
views, and its constructor says which tie each argument fills: `pub Edit(list: &mut
List<String> into @list)`. A bare `@t` is a tie of the value being made. An argument with no
`into` is only read, and the struct is not tied to it. A function building one over its
parameters writes the same, `fn merge(a: … into @into, b: … into @from) -> Merge`, and a
method handing one out says where its ties are with `in`, `-> Merge in (self@a, self@b)`.
`into` is a keyword only there. This revises D-0093 point 3: a view struct has one tie for
each it declares, and is alive while all of them are.

**Why it matters.** It is the program the T-0460 report wanted: an undo guard over two of
`self`'s parts that only `Editor` hands out, `Editor.begin() -> Edit in (self@ws,
self@history)`, whose kill comes out today as `ed@ws`. And a constructor that only reads an
argument no longer ties the struct to it, so `Cursor(src.as_str(), &opts)` lives on after
`opts` changes.

**To build.** Parse `into @t` on a parameter (`dz_parse`), and check that it names a tie the
struct declares, on a reference, slice, `&str` or view parameter (`dz_check`). Bind each tie
at the call to the argument's origins, exactly as given, and hold the body to it: storing in
a field what no `into` lets is `DZ0414`, and `dz fix` adds the `tie` and the `into @t`
(`dz_flow`). std's adapters that declare no tie (`Map`, `Filter`, `Indexed`, `Chars`) gain
one per field that holds a view. Then spec §6.7 and D-0093's point 3, a §21 row, and the
site's pages that show a view struct.

**Done when** the `Doc`/`Edit` program in T-0460's rule 3 runs and prints 2, the three
refusals under it are refused, `Cursor` lives on past a change to `opts`, and the
`Editor.begin()` guard over `(self@ws, self@history)` checks.

## Where the code is

| What | Where |
|---|---|
| `into @t` parsed | `crates/dz_parse/src/item.rs`, `parse_into_tie`; `Param.into` in `dz_ast` |
| Where `into` may be written (`DZ0915`, `DZ0916`) | `crates/dz_check/src/ties.rs`, `check_into`, `made_view_struct` |
| A function's `into` as its `in` | `crates/dz_check/src/lib.rs`, `fn_sig_inner`; skipped by `ties::check` (`filled`) |
| The call: a struct views its `into` arguments | `crates/dz_flow/src/ties/body.rs`, `invoke`, after the `ReturnTie` match |
| The body: what a constructor keeps in a field | `crates/dz_flow/src/ties/body.rs`, `Kept`, `kept_in_field` |
| Its refusals and the fix | `crates/dz_flow/src/ties/report.rs`, `report_kept` (`plan` picks the tie) |
| A function's body over an argument with no `into` | `report.rs`, the `invalid_returns` loop (`filled`) |
| A field's whole span, for the inserted `tie` | `FieldSig.decl` in `crates/dz_check/src/lib.rs` |
| Tests | `tests/run/view_struct_ties`; `tests/errors/into_*`, `view_struct_keeps_*`, `edit_guard_*`, `function_builds_*`; `dz/tests/fix.rs`, `a_view_struct_keeping_an_argument_is_given_into`; `tests/parse/ties.dz`, `tests/fmt/ties.dz` |
