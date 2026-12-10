---
id: T-0548
title: "dz placements --heap: only what goes on the heap or in a shared region, and why"
milestone: M22
status: done
kind: feature
area: tooling
---

**Asked for and done on 2026-12-10** (the user: "maybe we can do like `dz placements --heap`
to check if something is on the heap or shared region and explain why"). The editor's hover
shows one allocation's placement; `dz placements` lists all of them, 410 in the roguelike, of
which 45 leave a region. Finding those meant reading the whole list.

## What was done

- `dz placements --heap` lists only the sites on the heap or in a shared region, the two that
  cost more than a region (a shared region takes a lock), each with its reason, as the full
  listing gives it. Where the use that decided a heap placement is on another line, its line
  follows: `heap: handed on by `names.append` from `other` (line 432)`. The last line counts
  them against every allocation: `113 allocations: 5 on the heap, 0 in a shared region`, or
  `17 allocations, none on the heap or in a shared region`.
- A result or a home is not listed: it goes where its caller's site says, and that site is
  listed in its own right.
- `--format=json` takes it too, and lists the same sites as the full JSON does, `at` included.
- A reason naming a call through a function value said "passed to `a function value`", as if
  the words were code; it now says "passed to a function value" (`call_quoted` in
  `dz_flow`'s placement), in the editor's hover too.

The test: `dz_placements_heap_lists_only_what_leaves_a_region` in `crates/dz/tests/run.rs`,
on `tests/run/regions` (five heap sites, two decided on another line) and
`tests/run/branch_temporaries` (none).

## Where the code is

| Piece | Location |
|---|---|
| The flag, the filter and the summary | `crates/dz/src/main.rs`: `build_args` (`--heap`), `cmd_placements` |
| A placement and its reason, `Decision::Heap { why, at }` | `crates/dz_flow/src/placement.rs`: `Decision`, `label` |
| How a reason names a call | `placement.rs`: `call_quoted`, `call_name` |
| The test | `crates/dz/tests/run.rs`: `dz_placements_heap_lists_only_what_leaves_a_region` |
