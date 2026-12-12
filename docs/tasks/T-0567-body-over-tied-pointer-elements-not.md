---
id: T-0567
title: A body over a tied pointer's elements is not held to its clause outside std (issue 44)
milestone: M12
status: done
kind: bug
area: ownership
---

Reported as [issue 44](https://github.com/dazzle-lang/Dazzle/issues/44) (2026-12-12),
"Element access through a `tie` source clears an established kill, so DZ0415 is missed".
Safe code that was wrong: a use after free the checker accepts, with `dz check` clean and
`dz fix` writing nothing.

## The bug

A function that indexes the array behind a tied pointer anywhere, once, inside `unsafe`, is
not compared with its `kills` clause, so a kill it makes in safe code goes unreported and
every caller believes the clause:

```dz
struct Stack {
    m_data: own ^mut i32 = null
    m_len: usize = 0
    m_cap: usize = 0
    tie @items = m_data

    fn grow(&mut self) kills self@items { … c::malloc, copy, c::free, m_data = fresh … }

    pub fn first(&self) -> &i32 in self@items {
        return unsafe { &m_data[0] }
    }

    pub fn add(&mut self, v: i32) {    // no clause: DZ0415 is missed
        self.grow()
        unsafe { m_data[m_len] = v }   // this line is why
        m_len += 1
    }
}

fn main() {
    let mut s = Stack{}
    for i in 0..4 { s.add(i) }
    let r = s.first()
    s.add(99)                          // frees the array r points into
    println!("first is {}", r)
}
```

On master at 2b5070d2: `dz check` clean; `dz run` (debug) traps in `TieGuard` ("`Stack::add`
killed `self@items`, which its clause does not name", T-0116); `dz run --release` prints
`first is 1535255942`, and valgrind reports an invalid read 0 bytes inside a freed block.
Delete the `unsafe { m_data[m_len] = v }` line and DZ0415 is reported at `self.grow()`.

**The cause is not a cleared kill**, as the issue guesses. Indexing a tied pointer makes
`index_origins_at` mark the body `incomplete` ("the type declares no `tie [*]` for this
pointer", or "a body over a tied pointer's elements is trusted" where it declares one), and
`analyse_body` compares an incomplete body with its clause only when it is in `std`
(`in_std`, T-0456). The kill is still found; it is never compared. `dz fix` writes its
clause from the same comparison, so it writes nothing.

The trust was made for `std`'s hand-written clauses (spec §6.7 and D-0093 name only
`std`'s bodies as trusted). T-0456 established that a kill the walk did find is a lower
bound, so one the clause leaves out is a real omission, and held `std` to it; user code was
left on the old rule.

## The fix, in four parts

1. **Compare every body with its clause by the kills the walk found**, except where the
   clause itself did not resolve. Tried on 2026-12-12, uncommitted: in `analyse_body`,
   replace the `incomplete.is_empty() || in_std` gate with "no `incomplete` item says the
   body's tie paths do not resolve". `cargo test -p dz_flow -p dz_driver` passed, and `dz
   check` over the 203 projects in `examples/`, `tests/run/`, `tests/workspace/typed/` and
   `tests/bench_programs/` changed only `tests/run/tie_guard` (part 4). It also catches a
   second miss: `unsafe { m_data[i] = v }` on a `String` element of a type with `tie [*]`
   kills `self[*]`, which master accepts with no clause.
2. **`sends` is skipped the same way.** `report_homes` returns early on an incomplete body;
   `analyse_homes`' filter of `incomplete` (`body.rs`, "Where the views walk gives
   up is not where homes are lost") lets "a body over a tied pointer's elements is trusted"
   through but not "the type declares no `tie [*]` for this pointer". So in a type with no
   `tie [*]`, `replace(&mut self, i, v: String)` storing `v` into an element is not asked
   for `sends v to self` (DZ0421), which it is with `tie [*]`. Add that reason to the
   filter, after a test that fails today, and check the homes walk follows elements in
   that shape. A change to placement: measured by the rules in `CLAUDE.md` (`bench_ab`,
   the `what_the_corpus_sends_out_of_a_region_is_pinned` snapshot, `bench_pins`).
3. **An element assigned in a type with no `tie [*]` asks for a clause no one can write.**
   With part 1, `unsafe { m_data[i] = v }` there asks for `kills self.m_data[*]`, through a
   field callers cannot see, while `destroy(m_data[i]); construct(m_data[i], v)` asks for
   `kills self@items`. They do the same; the assignment should read as the second does.
   A caller cannot hold a view into such an element's own memory (DZ0414: "points into
   `self.m_data[*]@text`"), so `self@items` is all it needs to know.
4. **Tests.** `tests/errors/` programs: the issue's (DZ0415 at `self.grow()`); an element
   assigned with `tie [*]` (DZ0415, `self[*]`); the program above with `kills self@items`
   written (DZ0413 in `main`); an element assigned with no `tie [*]` (DZ0415 asking for
   `self@items`). `tests/run/tie_guard` is this bug on purpose, to exercise the run-time
   guard, and is now refused at compile time: rewrite its wrong function to kill where
   the walk cannot see, a write to `m_data` through a raw pointer, so the guard stays
   tested.

Not a language change (§6.7 already holds a body to its clause, and trusts only `std`'s):
`docs/log/`, no §21 row. Comment on the issue and close it once landed (the user's call).

What stays out of reach by design: a kill the walk never sees, `c::free(m_data)` inside
`unsafe` with the pointer left as it was. That is what `unsafe` vouches for (§1.1); the
debug `TieGuard` catches it only when the pointer field changes.

## What was done (2026-12-12)

- **Part 1** as tried: `analyse_body` compares every body with its clause unless its clause
  did not resolve (`clause_known`). `tests/errors/kill_unsaid_beside_element_access.dz` is
  the issue's program, `kill_unsaid_element_assigned.dz` the second miss; `dz fix` writes
  `kills self@items` on the issue's function,
  `fix_writes_the_kill_of_a_body_that_indexes_its_array` in `crates/dz/tests/fix.rs`.
- **Part 2**: `analyse_homes` lets "the type declares no `tie [*]` for this pointer"
  through as it did "a body over a tied pointer's elements is trusted", so a type with no
  `tie [*]` is asked for its `sends` as one with it is:
  `tests/errors/send_unsaid_into_an_untied_element.dz`. It changes diagnostics only, not
  placement: every bench program, `tests/run/` program and example generates byte-identical
  C with and without the change (`dz c` of each, both in one directory), and the four that
  make no C on this machine (`roguelike_frames`, `breakout_sim`, `roguelike_sim`,
  `ecs_side_by_side`) fail alike on both. So there was nothing for `bench_ab` or the pins to
  measure, and the region snapshot did not move.
- **Part 3 was not a bug.** The clause the untied assignment asks for is written the way
  every private field's is: the help offers `tie @data = m_data[*]`, and with it
  `kills self@data` is accepted. A kill of `self@items` ends a view in `self@data` (the
  tie over `m_data` covers `m_data[*]`), so `replace`'s `kills self@items` is enough; both
  were checked by a caller holding `text(0)`, `-> &str in self@data`, across each call
  (DZ0413 for both). Left as it is.
- **Part 4**: `tests/run/tie_guard`'s `push_wrong` now replaces `m_data` through
  `let field: ^mut own ^mut i32 = &mut m_data`, which the walk does not follow, so the
  program checks clean and the debug guard still traps; its mangled header comment (a
  PowerShell `` `n `` for each newline) is mended. The DZ0413 program in part 4's list was
  left out: it passes on master already, once the clause is written, and tests nothing new.
- **Regression tests beyond the parts**, `tests/errors/`:
  `container_by_hand_clauses_cut_short.dz`, a container whose `push`, `swap`, `set` and `pop`
  each leave a kill out (four DZ0415, none on master), one per kind of element operation;
  `container_by_hand_with_its_clauses.dz` and `untied_container_by_hand_with_its_clauses.dz`,
  the same with every clause right, with and without `tie [*]`, accepted, so the comparison
  never asks a correct container for more; `untied_elements_named_by_a_tie_of_their_own.dz`,
  a caller's view in `@data` ended by a kill of `@data` and of `@items` (part 3's check);
  `kill_clause_unresolved_beside_element_access.dz`, a clause naming no tie reported once,
  DZ0562 with no DZ0415. That last one does not reach `clause_known`: with the guard taken
  out it still gives DZ0562 alone, since the checker stops at the clause first, so the guard
  is for a body the walk meets with no checked signature (the LSP's half-typed source).

## Where the code is

| What | Where |
|---|---|
| The comparison and its gate (`clause_known`) | `analyse_body`, `crates/dz_flow/src/ties/body.rs` |
| Where indexing a tied pointer marks the body incomplete | `index_origins_at`, same file |
| The homes walk's filter of `incomplete` | `analyse_homes` (`found.incomplete = …`), same file |
| `sends` and homes reported | `report_homes`, `crates/dz_flow/src/ties/report.rs` |
| DZ0415 reported, and the clause `dz fix` writes | `report`, `crates/dz_flow/src/ties/report.rs` |
| The run-time guard and its test | `tie_guards`, `crates/dz_c/src/lower.rs`; `tests/run/tie_guard` |
