---
id: T-0456
title: std's clauses are not checked where its bodies are not followed
milestone: M12
status: open
kind: bug
area: ownership
---

Split from T-0386 (2026-12-07), whose `extend`, `insert_slice` and `fill` said no `kills` and
freed what a caller still viewed. Every program trusts `std`'s clauses, but a body the ties
walk does not follow throughout (`incomplete`: `construct`, `move_out`, `memcpy` through a
tied pointer, "a body over a tied pointer's elements is trusted") is never compared with its
clause, so `check_std` (`std_is_ownership_clean`) cannot catch a clause that says too little.

**Tried.** Comparing such a body's clause with the kills the walk did find (a lower bound,
so any one the clause leaves out is a real omission) and reporting it for `std` alone: in
`analyse_body` (`crates/dz_flow/src/ties/body.rs`) keep `compare_ties`'s result as
`partial_mismatches` when `incomplete` is not empty, and in `check_body`
(`crates/dz_flow/src/lib.rs`) report them when the body's file is `<std>`. It found seven:

| Function | Kill found | Clause the fix offers |
|---|---|---|
| `Deque::grow_to` (`deque.dz:219`) | `self[*]` | `kills self@items, self[*]` |
| `List::append` (`list.dz:211`) | `other[*]` | `kills self@items, other@items, other[*]` |
| `List::shift_up` (`list.dz:257`) | `self[*]` | `kills self@items, self[*]` |
| `List::shift_down` (`list.dz:272`) | `self[*]` | `kills self@items, self[*]` |
| `List::swap` (`list.dz:300`) | `self[*]` | `kills self@items, self[*]` |
| `List::exchange` (`list.dz:452`) | `self[*]` | `kills self@items, self[*]` |
| `List::move_to` (`list.dz:536`) | `self[*]` | `kills self@items, self[*]` |

Each kill is a `move_out` of an element, whose slot is then filled again by `construct`. A
view of an element's own memory, a short `String`'s inline text (T-0156) say, now sees
another element's: memory-safe, but the clause says the element survives. Decide per row
whether the clause should grow (`self[*]` ends views into what elements own, which `sort`
and `swap` callers rely on keeping today) or the walk should take a slot filled again as no
kill. Then land the check, so the next clause that says too little fails in a test.

## Where the code is

| What | Where |
|---|---|
| The comparison, skipped when `incomplete` | `analyse_body`, `crates/dz_flow/src/ties/body.rs` (`cx.result.mismatches`) |
| `std`'s bodies checked in the test suite | `check_std`, `crates/dz_flow/src/lib.rs`; `crates/dz_flow/tests/flow.rs` and `crates/dz_driver/tests/std_ownership.rs` |
| The clauses above | `crates/dz_project/src/std/collections/list.dz`, `deque.dz` |
