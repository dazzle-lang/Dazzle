---
id: T-1361
title: A clause that covers several references ends what each of them leads to
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Safe code, accepted, whose caller reads freed memory. Found by the whole suite: `kills xs` of a `&mut []String` was taken, since
T-1308, to cover what the elements own, and the caller of it with a slice of a `List` ended the list's memory alone. Looking for
its like, `tools/fuzz_nest.py` (every nesting of containers and references, with every clause that names a part of it) had 95
more of 2750 programs accepted by the compiler from before T-1308, four deep:

```dz
fn g(x: &mut List<&mut []List<i32>>) kills x[*][*]@items { x[0][0].reserve(1000) }
```

A caller followed the clause through one reference (`ended_in_elements`), and the body may end all that the clause covers. The
audits nested two deep, where one is enough.

## Built

- The caller walks the clause's path by its types. At each `&mut` and slice it goes on to what its own value refers to there
  (`load`), and where the path ends, it ends everything under it, through every reference below. Not what the fields of a view
  struct the path stops at refer to (T-1308), nor what is behind a `&`.
- `kills xs`, `xs` a slice, says nothing again: a slice owns no memory, and `dz fix` writes `kills xs[*]` (T-1342).
- `tools/fuzz_nest.py`, three deep in seconds, and with `--valid` for valid code refused. Three and four deep have none accepted now.

## Where the code is

| What | Where |
|---|---|
| the walk | `ended_through`, `follow` and `all_under` in `crates/dz_flow/src/ties/body/behind.rs` |
| who asks | `ended_in_elements` in `ties/body/views.rs` |
| which clauses a body may lean on | `says_what_is_behind` in `behind.rs` |
| the test | `tests/errors/clause_through_nested_references.dz` |
