---
id: T-1633
title: A closure that captured something left the function that made it
milestone: none
status: done
kind: bug
area: flow
filed: 2027-01-01
---

```dz
view struct Rule {
    pub least: i32

    pub fn over(&self) -> (view fn(i32) -> bool) in self@* {
        return fn(x) { return x > least }
    }
}
```

`rule.over()(3)` reads the stack of `over`, which has returned: a closure's record of what it captured is a local of the function it is written in. §7.8 said that a
closure is "never returned past what it captures", and the check took that as the captured thing's life alone, and not its record's. So it was accepted whenever what
it captured is the caller's: `self`, a field of it, or through a reference. One over a local, or over a parameter that is a reference, was refused, as the local dies.

**Since when.** 0.5.0 accepts it. 0.6 (built at `7afcf71`, of the day of the release) refuses it, by the first reference checker, which takes a closure for a place of its own. Since T-1452, after 0.6, the second
checker decides, and did not know of it. So `master` alone had it, and 0.5.

**Why no test caught it.** `closure_kept_past_a_capture.dz` has closures over `self` and over a `&P`, returned, and passes on both sides of T-1452: its functions say `in self` of a plain struct, which reaches
the struct's own bytes and no closure, so the second check refused them for the clause. What was accepted says `in self@*`, or is of a view struct. No fuzzer returned a closure at all. And had one, AddressSanitizer on Windows
says nothing of a stack used after a return unless asked: `fuzz_closures`, `fuzz_ties`, `fuzz_kills` and `fuzz_views` ask now. The programs that 0.6 refuses are in `closure_outlives_its_function.dz`, each with `self@*`.

**What else T-1452 loosened by the same argument**, that what a value views is all there is to ask of it: nothing found. The argument fails for memory of the frame that the lowering gives no name. Twenty-eight other ways to return a view of the
frame were tried, each with `in s` and `in s@*`: array literals, texts, tuples, `or`'s value, payloads, a loop's copies and counters, iterators, clones, parameters by value. Each is a temporary or a local with an end, and is refused. A closure's record was the only one without.
And `DZ_FIRST_CHECK` was asked of every program of the corpora and of `fuzz_closures`, each alone: what only the first check refuses in them is right programs, those that T-1452 lists, 422 in which a closure replaces an `Rc`, which is
allowed (T-1365), and `function_given_back`.

**Every way out is refused** (`DZ0413`): a return, of it or of a struct, a list, a tuple, an optional or a generic's result that holds it; a place the caller lent, a field of `self` and a list's element; from a loop,
a `defer`, a closure inside a closure, a trait's default method and a generic one. And a closure made in a pass of a `parallel for` does not leave the pass: in C a pass is a function. A static, a union's payload and a channel take no view at all
(`DZ0517`, `DZ0599`), as before.

**Held by** `tests/errors/closure_outlives_its_function.dz`, `tests/run/function_given_back`, and the family `leaves` of `tools/fuzz_closures.py`: 406 programs, of which the compiler before this took 82 wrong ones. 104 are accepted now, and
each runs right under AddressSanitizer with every value on the heap and with the use of a stack after a return looked for.

**Old against new**, over `tests/`, `fuzz_closures`, `examples/` and the eight bindings with their examples: 82 programs went from accepted to refused, each of them one of the `bad` ones of `leaves`, and `closure_outlives_its_function.dz` is refused in 17 places for 3. No
right program is refused. `std` is accepted.

**For the owner, not built:** a closure that owns what it captured, by copying or moving it, could be returned and kept. That is a change to the language, which D-0112 leaves for later. The case met here, a rule that returns
its test, is written today as a method that is the test, `fn passes(&self, x: i32) -> bool`, and a closure at the call: `xs.filter(fn(x) { return rule.passes(x) })`.

| What | Where |
|---|---|
| the name a closure's record has, and where it ends | `ExprKind::Closure` in `crates/dz_flow/src/steps/values.rs`; `captures_last_as_the_function`, `captures_from` in `steps/lower.rs`; `passes` in `steps/loops.rs` |
| what is told | `Told::Closure`, `closure_at`, `crates/dz_flow/src/steps/ties/words.rs`; `decide` in `crates/dz_flow/src/lib.rs`, which says no second thing of the same closure |
| where C keeps it | `self.envs`, `crates/dz_c/src/lower/coerce.rs` |
