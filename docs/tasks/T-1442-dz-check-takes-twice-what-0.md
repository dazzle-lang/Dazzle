---
id: T-1442
title: dz check takes twice what 0.5 took on the roguelike
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

`dz check examples/roguelike` took 2.05 s, and 1.1 s with 0.5.0. `--timings` puts the difference in `ownership` and `instantiate generics`. The two compilers of that measure were not built alike: phases that nobody had
changed took 1.2 times as long in the newer one. Built by one recipe, and run in turn, the new one took 1.6 times what 0.5.0 did.

What a profile of the two phases found, and what was done:

- **A fifth of `ownership` was a whole walk of the ties of every body of the program**, which a program with a `#[thread_local]` and something `parallel` asks for (T-0897, new since 0.5), to find what goes to another thread. Only
  a body with a `parallel`, a `parallel for` or a call that `lends` can send any, and one that may run such a body: those are found first, and only they are walked.
- **A sixth of it was the walk that follows homes** (`analyse_homes`), of every body a second time. A body with no input that a home is followed for sends none and returns none, so it is walked only where its signature says that
  it does.
- **A check made its instances twice** where one may do what only the main thread may: once to look for what is wrong, once to have them. Having them says all that looking does, so where it says nothing it is the
  only one made.
- **A quarter of `instantiate generics` asked of each value whether its type holds a function that writes through a view**, and a tenth of `ownership` whether it holds a view: the same few types at nearly every expression, their
  fields made again each time. Each type is asked once.

| `dz check examples/roguelike`, 15 runs of each in turn, i5-13500, ms | `ownership`, median | `instantiate generics`, median | all, least |
|---|---|---|---|
| 0.5.0, with its own roguelike | 550 | 48 | 828 |
| before | 872 | 168 | 1307 |
| only what may give to a thread is walked for it | 740 | 170 | 1144 |
| homes followed where there are any | 684 | 168 | 1086 |
| instances made once | 689 | 123 | 1024 |
| each type asked once for a function in it | 647 | 70 | 929 |
| and for a view in it | 588 | 70 | 881 |

The least of all is given, and not the median, for reading the manifests took from 15 ms to over a second from one run to the next, before these steps too; that is not looked into here.

The second check (T-1434) is 45% of what is left of `ownership`, and 0.5.0 has none.

**What is left is spread thin.** The largest that is not a check's own walk is lowering bodies for `births::find` (T-1440), 12%, which each body's own check then takes. After it come the types' fields (8%), the clauses of a call
worked out again by each of the two walks of the ties, and allocation all over.

## The findings and the C are the same

`dz check --format=json`, what it says and how it ends, and what `dz c` says and every C and C++ file it writes, are the same before and after, byte for byte: 13179 programs, 3623 of them with C, those of `tools/steps_compare.py`'s corpora
and of `tests/steps`.

What goes to another thread was also worked out both ways, by every body and by the chosen ones, and compared in every one of those programs, not only those with a `#[thread_local]`: no difference. About thirty of them send any.

## What is kept, and what is not

A type's answer is kept with the finished type table (`TypeTable::kept`), by its symbol and type arguments. **Not that of a type with a parameter in it**: the types of two bodies' `#for` fields are equal by `==` and may differ in
whether they are a `view`. `what_a_list_of_field_types_holds_is_asked_of_each` holds it.

## Where the code is

| What | Where |
|---|---|
| which bodies are walked for what goes to a thread | `crates/dz_flow/src/thread_reads.rs`: `walked`, `Lending` |
| the walk that follows homes | `crates/dz_flow/src/ties/body.rs`: `analyse_homes` |
| instances made once | `crates/dz_driver/src/lib.rs`: `analyse_selecting` |
| each type asked once | `crates/dz_check/src/lib.rs`: `once_of`; `sigs.rs`: `Answers`, `asked` |
| who asks | `crates/dz_check/src/ties.rs`: `holds_view`, `holds_mutable_view`; `threads.rs`: `holds_view_fn` |
| closures that another thread runs | `crates/dz_flow/src/given.rs`: `run_elsewhere` |
