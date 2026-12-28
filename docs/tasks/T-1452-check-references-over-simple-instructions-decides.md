---
id: T-1452
title: The check of references over simple instructions decides
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

Since T-1434 a program was refused where either of the two checks of references refused it. That kept right programs out that only the first, over the tree,
refuses: T-1374, T-1378, T-1380, T-1381, T-1444. The second decides now, as step 2 of T-1394 has it.

- **A body in which the second finds nothing is accepted**, whatever the first says of its references. What both refuse is told in the words of the first.
- **The first still decides alone** what the second does not ask: what is in several homes, what a raw pointer is of, a function made a value for a type whose `drop` gives back what it lends (T-1119),
  and `DZ0420`. The second accepts two arguments that lead to one `Rc`'s value where no body called opens it, and a change to a body may refuse no caller.
- **A rule that the second lacked**: a loop walks the memory that its iterator's tie names. `HashMapIter` finds its entry anew at each pass, by its number, so an `insert` in the loop reads nothing freed, and goes on
  with other entries. The loop has a view of what the ties name now, used before each `advance` (`Lower::walks_by_a_tie`, `Walk::walked_by_ties`).
- **Rules of C and C++ that the second lacked** (§15.1, §15.2), which the whole suite showed: it did not know a header's function
  for C's, so what C may call back ended nothing. C may write any of its globals whenever it runs, so what is in one ends, and in memory of the caller's that may be one
  (`Does::into_c`, `Walk::runs_c`); an object of C++'s with a destructor is on the heap, so another written over it is elsewhere (`Hop::Object`), while a method of its own
  leaves it where it was (`Kind::Changed`); and what refers to the place of a pointer that a recipe's `frees` says is freed ends there (`Walk::frees`, `freed_at`). A C++ class with no destructor may keep memory behind a raw pointer too, so what a method of any class gives is anywhere in the object (`Places::is_a_class`);
  that a function which calls one says no `kills` is T-1453.
- **`DZ_FIRST_CHECK`** has `dz check` refuse what either does, which is how the two are compared.

## What was run

- `tests/flow`, `tests/errors` and `tests/steps`, 851 files, with and without `DZ_FIRST_CHECK`: they differ in six, each looked at. Four functions of `reference_to_a_view_handed_on` and one of
  `list_kept_in_a_view_struct_changed` keep a `&` of a slice, which is the slice; `Names::pop` says `kills self@items`, and a `String`'s text ends with the array that the `String` is in, as a short one is in it
  (an element that owns memory apart, a `Box` or a `List`, still needs `self[*]`, and both checks say so); the rest are of `tests/steps`, and right.
- The battery of T-1421 and T-1436: of the bad programs of `fuzz_std_views` (15716), `fuzz_nest`, `fuzz_closures`, `fuzz_walks`, `fuzz_held` and the audits', `dz check` accepts none.
- `tools/fuzz_ties.py --newly`, which runs under AddressSanitizer what only the first refuses: 17 800 random cases, 109 accepted only now, every one clean, and
  `tools/fuzz_kills.py`, which puts one line that ends memory into the programs of the repository: none that reads freed memory.

## Where the code is

| What | Where |
|---|---|
| who decides | `crates/dz_flow/src/lib.rs`: `decide` |
| the codes that the second answers for | `crates/dz_flow/src/steps/ties.rs`: `SAID` |
| the memory a loop walks | `crates/dz_flow/src/steps/loops.rs`: `walk`; `steps/ties/clauses.rs`: `walked_by_ties` |
| its tests | `tests/run/right_references`, `tests/flow/loop_kills_its_container.dz` |
