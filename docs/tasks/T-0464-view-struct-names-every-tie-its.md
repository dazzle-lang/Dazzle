---
id: T-0464
title: A view struct names every tie, and its constructor fills each with into @t
milestone: M12
status: open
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
| A view struct's one tie today | `crates/dz_flow/src/ties/body.rs`, "In a view struct whole" in `invoke`, `Origin::broadened` |
| A struct literal's ties (T-0461) | `crates/dz_flow/src/ties/body.rs` |
| Tie declarations, checked | `crates/dz_check/src/ties.rs` |
| A parameter's `in` clause, parsed | `crates/dz_parse/src/item.rs`, `parse_tie_path` |
| The rule today | spec §6.7, D-0093 point 3 |
