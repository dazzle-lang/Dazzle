---
id: T-1396
title: a guard taken in a while condition is never dropped
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-27
---

```dz
fn ends(h: &mut Rc<Noisy>) { while (h or return).n > 0 { h = null } }    // the value is never freed
```

`or` on an `Rc` holds a strong one of its own until its block ends (spec §14.5). In a `while`'s condition the C declared it in the
loop's own statements, once a pass, and gave its drop to the loop's scope, which has no end where drops are run: only a `return` or
a `break` past it ran one, the last pass's.

## What else

- **A guard on the right of `&&`, `||` or `or` did not build in C**, in any statement: `if k && (h or return).n > 0`. It was
  declared in the branch and dropped after it.
- **A way out before what the last pass held**: `while (h or return).n > 0 && (k or return).n > 0`, left by the first on its second
  pass, dropped the first's guard and not the second's, whose place in the code is after it. The same of a value lent with `&`,
  `(h or return).n > 0 && read(&make())`.
- **A use after free in safe code**: `while next(&mut p, &make(i))`, where `next` reads the text it kept in `p` on the last pass. The C
  dropped the last pass's value there, and the ties check did not know. It is `DZ0413`, and so is the same through a guard.

What a condition makes else was tried and was right: temporaries of a call or a receiver, an optional's, a block's, an `if let`'s and a
`switch`'s inside it, a `format!`'s text, a comparison's, with every way out of the loop.

## What it does now

What a condition lends or holds is declared in the block around the loop, with a flag. The first thing a pass does is drop what the last
one held, before the condition begins, as the spec said (§6.5, r361); the C did it where the condition made the next one.

## Where the code is

| What | Where |
|---|---|
| a guard | `ExprKind::Guarded` in `crates/dz_c/src/lower/exprs.rs` |
| a value built on a branch and dropped by the block | `built_at`, `built_there`, `held` in `crates/dz_c/src/lower/args.rs` |
| the last pass's drops | `last_pass_ends` in `crates/dz_c/src/lower/stmts.rs` |
| the same in the ties check | `last_pass_ends` in `crates/dz_flow/src/ties/body/loops.rs` |
| the tests | `tests/run/guard_in_a_condition`, `tests/errors/kept_from_a_condition.dz` |
