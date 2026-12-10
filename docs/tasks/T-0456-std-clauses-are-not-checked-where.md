---
id: T-0456
title: std's clauses are not checked where its bodies are not followed
milestone: M12
status: done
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

## What was done (2026-12-10)

Neither way the task offered was right as a whole: one row was a real omission, the other
six were the walk's misreading.

- **The walk.** Inside `unsafe`, `move_out` of a slot now ends the slot's own bytes at once
  (a view into the array), and what the element owns only when the block ends without a
  `construct` having put it back into a slot of the same container, or of a raw array the
  body holds in a local of its own (`move_to`'s `fresh`). So `swap`, `exchange`,
  `shift_up`, `shift_down`, `move_to` and `Deque::grow_to` kill no `self[*]`, as §6.7
  says a view into an inner list survives them, and their clauses stand.
  `move_element_out`, `put_element_back` and `end_moves_out` in
  `crates/dz_flow/src/ties/body.rs`.
- **`append`** was a use after free in safe code: `let first = b[0].as_slice()`, of a
  `List<List<i32>>`, then `a.append(&mut b)` and `a.clear()`, and `first[0]` read freed
  memory (valgrind: 20 bytes inside a freed block of 512). Its clause now says `other[*]`,
  as the spec's `give` does for what a `sends` hands from an input (§6.7, r237).
- **The check landed.** `std`'s bodies are held to their clauses even where the walk did
  not follow all of them, by what it did find (`in_std` in `analyse_body`), so
  `std_is_ownership_clean` fails on the next clause that says too little.
- `tests/flow/list_moves_keep_inner_lists.dz` pins both: a view into an inner list
  accepted across growing, `swap`, `insert` and `reverse`, refused across `append`.

The earlier "measured" note that growing the clauses would cascade into `push`, `sort` and
the rest is why the second way was taken; a view of a short `String`'s inline text was
already ended by all of them through `@items`.

## Where the code is

| What | Where |
|---|---|
| The comparison, made for `std` even when `incomplete` | `analyse_body` (`in_std`), `crates/dz_flow/src/ties/body.rs` |
| An element moved out and put back | `move_element_out`, `put_element_back`, `end_moves_out`, same file |
| `std`'s bodies checked in the test suite | `check_std`, `crates/dz_flow/src/lib.rs`; `crates/dz_flow/tests/flow.rs` and `crates/dz_driver/tests/std_ownership.rs` |
| The clauses above | `crates/dz_project/src/std/collections/list.dz`, `deque.dz` |
