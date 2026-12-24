---
id: T-1090
title: What the last statement of a `!-> void` function looks into is never dropped
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

GAME-29 of `docs/audit-game-2026-12-24.md`. `if let &mut h = rc.clone() { … }`, last in a function that is
`!-> void`, never dropped the clone.

The body of such a function is lowered as a value is, into `Dest::Return`: where a branch of its last
statement ends, the function returns. Every other `return` drops the temporaries of the statements around it
and then the scopes. The one at the end of a block dropped the scopes only, and the path that would have
dropped the temporaries, after the `if`, was cut off by that same `return`. So everything a last statement
holds for its branches leaked: what an `if let` looks into, what a `switch` is on, and what stood around a
nested one, whether the binding was a reference or the value came from a part (`two().b`). A function that
returns a value has a `return` written in each branch, and `-> void` is not lowered so; both were right.

**A second one, in the same line.** The last statement did not say that it was a statement of its block, so a
`&make()` written in it was kept to the end of the function rather than of the block (§6.4). Where the
statement was in a branch, a `return` in the clause of an `or` dropped it on a path that never made it, which
crashed: `try_read(&make("lent"), true) or { return error("left") }` in an `if let`.

**How it was looked for.** A script writes functions, each one of 57 last statements over an owned temporary
in one of several blocks, with each kind of result and body, as a function, a closure, a method and a generic
function. It ran 7,400 of them picked at random: each value made is dropped once, and a body that ends in
`return` drops in the order the end of the block does. 970 of those ran under AddressSanitizer, with regions and
with everything on the heap. What it found besides has tasks of its own.

`for`, `while`, `or` clauses, `defer`, the passes of a `parallel for`, `#profile`, `#for`, closures and every
other kind of result were right already.

## Where the code is

| What | Where |
|---|---|
| A block's statements, and the end of the body | `block_stmts_in` in `crates/dz_c/src/lower/scopes.rs` |
| What a statement of the innermost block is | `of_a_statement` in `crates/dz_c/src/lower/stmts.rs` |
| Where `&make()` is kept | `hold` and `held` in `crates/dz_c/src/lower/args.rs` |
| The test | `tests/run/last_statement_drops` |
