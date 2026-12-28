---
id: T-1528
title: A literal is not read as what a wanted optional holds
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** `return 5` gives an `i64?` its `i64`, and a literal of several values did not: `return (5, 7)` of a
`(i64, f32)?`, `[5, 7]` for a `([2]i64)?`, `&[1, 2]` for a `(&[]i64)?`, `fn(a) { … }` for a `(view fn(i32) -> i64)?` and `"x"` for a
`(const &cstr)?` were each refused, and so was a `const &cstr` itself for that optional. A `let` of the inner type first was the way round.

A tuple's part was converted to what is wanted there, except to a base, a trait's object or an `Rc` of a base, which an array's
element and a field are.

**What was done.** A literal is read as what the optional holds, whichever literal it is, and a part of a tuple is held to what an
argument is.

Found by `tools/fuzz_convert.py` (T-1531): the twelve places a value may be put did not agree.

## Where the code is

| What | Where |
|---|---|
| What a literal is read as | `wanted_inside`, `crates/dz_check/src/check/aggregates.rs`; its uses in `exprs.rs` and `closures.rs` there |
| Tests | `tests/run/literals_in_optionals` |
