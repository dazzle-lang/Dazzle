---
id: T-0531
title: A tuple of views of static text taken apart is refused as not followed
milestone: M12
status: done
kind: bug
area: ownership
---

**What it is.** Found 2026-12-10 building T-0455. A tuple of views taken apart from a call
whose views point at nothing that dies is refused, `DZ0436` "tuple view destructuring is not
modeled yet", in a plain `let` and an `if let` alike:

```dz
fn main() {
    let (name, rest) = "nothing here".split_once(" ") or return   // DZ0436
    let w = String("a b")
    let (p, q) = w.split_once(" ") or return                       // fine: views of `w`
}
```

The receiver is a literal, a `const &str`, so the call's result holds views of static text.
The ties check's `LetTuple` (`crates/dz_flow/src/ties/body.rs`, the `hir::StmtKind::LetTuple`
arm of `stmt`) takes each part's views from the value's `parts`, or every part from the
whole's `views` when the call returned the tuple whole; a value with neither, and not
`unknown`, falls through to the refusal, though it is the safest case: no part points at
anything that dies.

**Why it matters.** Splitting a literal is common in tests and examples, and the refusal
says "write it another way" about code that is plainly fine. The console's own case
(`if let (name, args) = line.split_once(" ")` on a `String`) works.

**What it would take.** In that arm, treat a value that is neither `known` nor `whole` but
has no views and is not `unknown` as a whole that points at nothing: each part gets no views.
Check it against `docs/soundness-ties.md` first, since this is the ties check: the question is
whether "no views, not unknown" can ever mean "not computed" rather than "static". Add the
literal case above to `tests/flow/` (accepted) and keep a case whose views are unknown refused.

**Done on 2026-12-14.** The task's question, whether "no views, not unknown" can mean "not
computed", has an answer in the walk: an empty value the walk lost track of is not `exact`
(T-0275), and a tuple with no parts, no views and no `exact` is made `unknown` where the
expression's value is finished (`passed`). So the arm takes an `exact` value with no views as a
whole that points at nothing, and each part as `exact` too; anything else with no views is
refused as before. `tests/flow/tuple_of_static_views_taken_apart.dz` holds a literal split in
a `let` and an `if let` (refused before, accepted now), a `String`'s split, and a tuple read
through a raw pointer, still `DZ0436`. `docs/soundness-ties.md` says when a value is taken to
point nowhere.

## Where the code is

| What | Where |
|---|---|
| The arm | `crates/dz_flow/src/ties/body.rs`, `stmt`, the `LetTuple` arm (`nothing`) |
| An empty tuple that was not followed made unknown | the same file, `passed` |
| What `exact` means | `Value::exact`, the same file |
| Test | `tests/flow/tuple_of_static_views_taken_apart.dz` |
| Why ties are sound | `docs/soundness-ties.md`, the induction's depth k + 1 |
