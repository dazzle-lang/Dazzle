---
id: T-0531
title: A tuple of views of static text taken apart is refused as not followed
milestone: M12
status: open
kind: feature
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

## Where the code is

| What | Where |
|---|---|
| The refusal | `crates/dz_flow/src/ties/body.rs`, `stmt`, the `LetTuple` arm |
| Why ties are sound | `docs/soundness-ties.md` |
