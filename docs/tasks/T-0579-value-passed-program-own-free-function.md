---
id: T-0579
title: A value passed to a program's own free function with `sends` or `in` is placed on the heap
milestone: none
status: done
kind: bug
area: memory
---

A function that says `sends name to names`, or returns `in (a@home, b@home)`, tells its caller
where the value ends up, and spec §6.7 says callers place by it. Through a method the caller
does: `names.push(name)`, or a program's own method with `sends v to self`, puts `name` in the
list's region. Through a free function it does not, and the value goes on the heap. Still so
after T-0566.

```dz
fn keep(names: &mut List<String>, name: String) kills names@items sends name to names {
    names.push(name)
}

fn longer(a: String, b: String) -> String in (a@home, b@home) {
    if a.len() >= b.len() {
        return a
    }
    return b
}

fn main() {
    let mut names = List<String>()
    let name = String("Ada Lovelace, the first programmer")
    keep(&mut names, name)                 // name: heap, passed to `keep`
    let first = String("Ada Lovelace, the first programmer")
    let second = String("Grace Hopper, who wrote the first compiler")
    let kept = longer(first, second)       // both: heap, passed to `longer`
    println!("{} {}", names.len(), kept)
}
```

Safe, only cautious: the value could live in `main`'s region.

**Built (2026-12-13).** Both halves of the program are in `main`'s region now. It took the
proposer and the region check both: the check sank every by-value argument it could not
follow, so a proposal the proposer made was refused there.

- **`sends name to names`**, `names` lent `&mut` as a local of the caller: the proposer stores
  `name` in that local (`sends_into`, `sent_to_argument`), and the region check follows it
  there (`placed_by_clauses`, `region_store`). The `sends` says the value may be stored,
  not that every call keeps it, so built on every pass of a loop it stays on the heap,
  "stored in `names` on every pass of a loop", as a method known only by its `sends` does
  (D-0097); `push` is known from its body to keep everything.
- **`-> String in (a@home, b@home)`** (`FnSig::ret_home`): each argument goes where the
  call's result goes (`result_in`), not as directly as a stored argument, since the callee
  may keep one and drop the other. The region check already gave the result the arguments'
  regions (`region_clauses`), and now does not refuse them first.

The corpus: `hazards_drops`' two `fallible(res(…))` (`in r@home`) and
`hazards_region_escapes`' `generic_keep(&mut h, s)` moved off the heap; two others kept the
heap with a more exact reason. `tests/run/clauses_place` runs it; the placement test
`a_free_functions_clauses_place_what_it_is_given` pins each decision.

**Measured** (`bench_ab --instructions`, Linux, clang, against e3a6a76d): every bench program
1.0000x in instructions (`short_threads` 0.9999x), peak and page faults the same; none of them
gives a value to a function with these clauses. `bench_pins` has no Linux pins to compare
with, only Windows', and this was not measured on Windows.

| Where | |
|---|---|
| The proposer | `crates/dz_flow/src/placement.rs`: `stored_by`, `sent_to_argument`, `sends_into`, `result_in` (in `fate_as`'s call arm), `surely_stored` |
| The region check | `crates/dz_flow/src/ties/body.rs`: `placed_by_clauses`, in the call's argument loop beside `stored_into`; `region_clauses` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
