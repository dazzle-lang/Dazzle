---
id: T-1397
title: the length of an array a call returns never calls it
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-27
---

```dz
println!("{}", three().len)            // printed 3, and `three` was never called
return (x or return 9).len             // returned 3 where `x` was `none`
```

An array's length is in its type, so the C was the number alone. What the length is asked of is run now, and what it makes is
dropped as the statement ends. For a name, or a part of one, there is nothing to run and the C is as it was.

With a call go the forms with none in them: an `or` that leaves, `return`, `break` or `continue`, a block, an `if`, and an
index that is not a literal, `grid[i].len`, which panics past the end as `grid[i][0]` does.

## Looked for elsewhere

Every other place where the answer is known from the types was tried, and each runs its operand: `is_empty()`, a comparison of two
`[0]i32` or two values of an `enum` with one variant, a `switch` with `default` alone, `==` with `none`, a loop over a `[0]T`,
`x as i32` of such an `enum`, `num() * 0`, `.clone()` of an empty struct and one passed by value, `let _ =`, a `static`'s
initialiser, which takes no call. `sizeof` takes a type and not a value, and `T::size` is of a type too.

## What it costs

The C of `tests/bench_programs` is the same.

## Where the code is

| What | Where |
|---|---|
| `.len` | `ExprKind::Len` in `crates/dz_c/src/lower/exprs.rs`, and `run` there |
| the test | `tests/run/length_of_a_call` |
