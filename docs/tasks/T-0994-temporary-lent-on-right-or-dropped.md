---
id: T-0994
title: A temporary lent on the right of `&&` or `||` is dropped where it is not declared
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found by `tools/fuzz_mix.py` with its new generator, 2026-12-24: 3 programs of the first 8. A correct
program whose C no compiler takes:

```dz
if n > 5 || total(&Pair{ a: mk(5) }) > 7 { return 1 }
```

The lent `Pair` lives to the end of the block (§6.5), and is made only when the right side runs, so its C is
declared above the branch with a flag that says it was made (`Lower::held`, T-0986). `held` knows it is on a
branch when the list of statements is not the one the statement began in. The right side of `&&` was
lowered into that same list and moved into its `if` afterwards, so the declaration went with it and the
drops stayed outside.

**Fixed** by lowering the right side into a list of its own from the start, as every other branch is.
`Lower::index` and `args_in_order` move statements too, but within one list.

Test: `tests/run/lent_in_conditions`: `if`, `else if`, `while`, `let` and `return`, with the right side run
and not run.

## Where the code is

| What | Where |
|---|---|
| `&&` and `||` | `crates/dz_c/src/lower.rs`, `binary` |
| Where a lent value is declared and dropped | `crates/dz_c/src/lower.rs`, `held` |
