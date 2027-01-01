---
id: T-1631
title: Checking a generic function with three adaptors in a row takes minutes
milestone: none
status: done
kind: bug
area: flow
filed: 2027-01-01
---

Found with T-1630, and older than it. `dz check` of this does not end within a minute with a debug build of `dz`:

```dz
fn g<view I: Iterate + Clone>(it: I, keep: view fn(I::Item) -> bool) -> i32 {
    let mut n = 0
    for _ in Filter<I>(it, keep).map(fn(x) { return 1 }).filter(fn(x) { return x > 0 }) {
        n += 1
    }
    return n
}
```

With two adaptors it takes a second, and so does a chain of any length over a container whose type is known.

T-1630 took out the work that was done twice. What is left is work on places that differ: one call of `walked_down` visits 67,000 places (18 s), for 118 slots that end
up with about 470 views each, and the body is gone over about ten times. Nearly all those views are of places whose root is `Caller(slot)`
(`Walk::caller`), what the caller may have put in a slot that nothing else says anything of: each level of the chain makes such places under the last one's, for
each type a view there may have, and the number of slots with something in them goes 56, 147, 419, 819.

To fix it, fewer places have to stand for the same. That changes what the checker can tell apart, so it is held against `docs/soundness-ties.md`, and not a
matter of speed alone.

## Done (2027-01-01)

**The time was the smaller half.** Given no limit, the chain above is refused: a right program, and so was every one of two steps or more where each has a function of the body's own. r552 says that as many chain as are wanted, which was so only
over a container whose type is known. Both are mended, and they are two changes:

- **A function kept beside a value of a type parameter** (`is_in_it`, `shows_its_closures`, `steps/ties/clauses.rs`). `Filter<I>` has an `I` and a function. What `I` holds is not known, so the function that `in self@*` gives back was taken for any there
  may be in the `Filter`, one of its own bytes too, and the next step makes that `Filter` a temporary. Now it is one of those the fields show, or one that the `I` holds, and then it is counted in the `I`.
- **What the caller's functions captured is one place** (`Walk::caller`, `steps/ties/state.rs`). A function type holds functions, and one that the caller gave captured others, of any type: so there was a place for each order of types on the way down, and
  that is where 56, 147, 419, 819 came from. They are one place now. Five steps take less than two seconds.

**The first accepts more, and rests on a claim**: no function value in a view struct points into what made it, because a closure that captured anything does not leave its function. That was false. The programs written to attack this found it, and it was
mended first (T-1633, r563). `docs/soundness-ties.md` says what both rest on.

**Attacked with**, each wrong program refused, and each accepted one run with every value on the heap and under AddressSanitizer, with no report:

- 558 programs where a trait's method called on a value of a type parameter gives a function value, a view struct with one, an optional or the trait's own type. It captured `&self`'s, a local, an argument or a slice of what the value owns; the value
  is a closure's holder, one that owns memory and has a `drop`, one of a type parameter itself, a held `Mutex`, an `Rc`; it is kept past the drop, the move, the change and the replacing of each, in a list, a field, behind a reference.
- 180 programs for the second: two function values of different types at different depths of one struct, a list, an optional, a tuple or a generic, one over a place that lives on and one over one that does not, and only the first given back or kept.
  The compiler before and this one say the same of all 180.
- 999 chains (`fuzz_closures --only chain`), in which one step alone captured what ends. And the other fuzzers of the check: `fuzz_closures`'s other five families (4,680), `fuzz_views` (1,919), `fuzz_held` (6,336), `fuzz_nest` (474), `fuzz_ties` (400) and `fuzz_kills` (1,500): nothing wrong accepted.

**Old against new**, over 7,149 programs, every one of `tests/`, the examples, the bindings and `fuzz_closures`: nothing that was accepted is refused. 352 differ, all of them chains in a generic function: 69 right ones are
accepted that were refused (40) or had no answer in ten seconds (29), 246 wrong ones that had no answer are refused, and 37 are refused at fewer places.

**Found beside it, and filed**: a chain over an `I` that is kept in a local (T-1634), and one whose function captured a slice (T-1635). Both are right programs refused, before this and after.

| What | Where |
|---|---|
| which function a result of a call may be | `shows_its_closures` and `find` with a `Ty::Fn` wanted, `crates/dz_flow/src/steps/ties/clauses.rs` |
| a place the caller filled | `caller`, `crates/dz_flow/src/steps/ties/state.rs` |
| what a callee may leave where | `walked_down`, `crates/dz_flow/src/steps/ties/calls.rs` |
| the tests | `a_long_chain_in_a_generic_function_is_accepted` in `crates/dz_flow/tests/steps.rs`, `tests/errors/chain_kept_past_what_it_reads.dz`, `tests/errors/function_of_a_type_parameter_kept.dz`, `tests/run/chained_adaptors`, `tests/run/function_given_back` |
