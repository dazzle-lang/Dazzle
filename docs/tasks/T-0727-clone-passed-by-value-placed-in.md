---
id: T-0727
title: A clone passed by value is placed in a region the region check then refuses
milestone: none
status: done
kind: bug
area: placement
---

## Done (2026-12-16)

The check now follows both, so the copies stay in the regions the proposer chose:

- **`join`**: where a parameter stays in the call, `call_inner` gives a copy argument to
  `passed`, which sees its site and holds it to the loop rule as any site is, before
  `continue`. Marking it seen alone would have let a copy made on every pass of a loop into
  an outer region through.
- **`Joined`**: a copy a constructor keeps as a field (`ctor_keeps`) is not sunk;
  `region_clauses` adds it to the result's regions through `passed`, which gives the copy's
  own site, where before it left copies out, since a copy's value carries the regions of
  what it copied and not its own.

`tests/run/clone_passed_by_value` has both, and both inside a loop. `dz placements --heap` on
it:

| | before | after |
|---|---|---|
| heap | 5 of 16: three "a copy the check does not follow", two "passed to `Joined`" | none of 16 |

`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` passes, and the
snapshot `what_the_corpus_sends_out_of_a_region_is_pinned` moved by its program count alone
(205 to 206): no line of the rest of the corpus moved.

`python tools/bench_ab.py` (Windows, clang, HEAD 59dd5ed2 against the working tree): all 16
bench programs get the same C from both compilers, so none is timed and none can be worse;
none passes a clone by value to a function or constructor of its own. The pins
(`bench_pins.py`) measure those same programs, so they cannot move either. Measured on
Windows only; Linux and macOS have the same C by the same reasoning.

**Found 2026-12-16**, writing `tests/run/named_arguments` (T-0068); not about names. Put in
any program of the corpus, each of these fails `dz_flow`'s
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`:

```dz
fn join(a: String, b: String) -> String {
    return format!("{}+{}", a, b)
}

struct Joined {
    pub a: String
    pub b: String
    pub Joined(a: String, b: String) {
        self.a = a
        self.b = b
    }
}

fn main() {
    let s = String("hi")
    let j = join(s.clone(), String("x"))   // Heap { why: "a copy the check does not follow" }
    let k = Joined(s.clone(), String("x")) // Heap { why: "passed to `Joined`" }
    println!("{} {}", j, k.a)
}
```

The proposer places the copy `s.clone()` makes in the caller's region, and the region check
refuses it, so the copy goes on the heap. Safe, and a placement lost: the two halves of
placement disagree, which the test exists to catch. No program in the corpus passed a clone
by value to a function or constructor of its own, so nothing caught it; `join(s.clone(),
s)` was refused outright until T-0726.

**Where each refusal comes from**, in the ties walk's call (`call_inner` in
`crates/dz_flow/src/ties/body.rs`), its loop over the arguments:

- `join`: the parameter stays in the call (`stays_in_call`), and the loop `continue`s
  without marking a copy's site seen. `analyse_regions` then refuses every site it never
  saw as "a copy the check does not follow". A copy for a parameter that stays in the call
  lives no longer than the call, so marking it seen there looks right:
  `regions_seen(&mut self.regions, site)` when `self.is_copy(*arg)` and the argument is a
  site in `by_call`.
- `Joined`: a value passed by value is the callee's, which may keep it anywhere, and falls
  through to `sink`, which refuses a copy's site. The proposer has to agree: either it does
  not place such a copy (read what `crates/dz_flow/src/placement.rs` proposes for a clone
  argument), or the check follows a constructor's parameter into the field it is stored in.

Done when both lines above, added to a corpus program such as `tests/run/named_arguments`,
pass that test with the copy in a region, or the proposer no longer places it. This moves
memory, so the user's rule applies: `dz placements --heap` on the program, then `python3
tools/bench_ab.py` and `python3 tools/bench_pins.py`, the table in this file, and every row
the snapshot `what_the_corpus_sends_out_of_a_region_is_pinned` moves explained. Not
measured on Windows.

## Where the code is

| What | Where |
|---|---|
| The check's walk of a call's arguments | `crates/dz_flow/src/ties/body.rs`, `call_inner` |
| A site never seen, refused as a copy not followed | `crates/dz_flow/src/ties/body.rs`, `analyse_regions` |
| A copy passed on, refused | `crates/dz_flow/src/ties/body.rs`, `sink` |
| What the proposer places | `crates/dz_flow/src/placement.rs` |
| The test | `crates/dz_flow/tests/placement.rs`, `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` |
| A constructor's kept arguments in its result's regions | `crates/dz_flow/src/ties/body.rs`, `region_clauses` |
| The program that holds it | `tests/run/clone_passed_by_value` |
