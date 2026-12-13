---
id: T-0621
title: A macro's expr capture written twice is evaluated twice
milestone: none
status: done
kind: design
area: language
---

§12: "`$x` emits a capture exactly as it was written." The spec's own `max!` expands to
`if $a > $b { $a } else { $b }`, so `max!(next_id(), 3)` calls `next_id()` twice. §12.4 says
hygiene makes a macro safe to use without reading its body; this is the one way it is not.
C's macros have the same trap, and so do Rust's `macro_rules!`, where it is avoided by habit.

**To settle (the user's call):** an `expr` capture written more than once is evaluated once,
into a hygienic local, in the order the pattern captured it; or writing one more than once is
an error unless it is a `literal` or an `ident`. Language change: a §21 row.

**Decided, 2026-12-13, by the user: a capture is still substituted as written, as C's and
Rust's macros substitute theirs, and an `expr` macro's expansion may bind one once.**
Building the first answer (document it, and have `max!` bind once) found that an `expr`
macro could not: `let a = $a` in its `expand` was `DZ0203`, since Dazzle has no block
expression, where Rust writes `{ let a = $a; … }` or `match $a { a => … }`. Of the options
then put (let expansions bind; block expressions for the whole language; only document it;
evaluate once on its own, refused since a hidden `let` would move a `String` the macro only
read), the user took the first:

```dz
macro max -> expr {
    pattern { ( $a: expr , $b: expr ) }
    expand {
        let a = $a                  // evaluated once
        let b = $b
        if a > b { a } else { b }   // the last expression is the macro's value
    }
}
```

An `expr` macro's expansion is `let` statements, then one expression, its value. The
`let`s are the expansion's own locals (§12.4), so `max!(a, 7)` with a caller's `a` works.
It is macro-only: ordinary code gains no block expression. An expansion that is one
expression, as every one is today, is unchanged. §12.1's `max!` binds both captures, and
§12.4 says a capture written twice is evaluated twice unless the expansion binds it.
Language change: a §21 row. No `expr` macro in `std` or `examples/`; three in
`tests/run/macros`.

**Built, 2026-12-13 (r271):** the expansion is read as the block expression the checker
already has, `ExprKind::Block`. Building it found two things. Ordinary code already accepts a
`{ … }` block as a value, which the spec never says, so the decision's "ordinary code gains
no block expression" holds only because it already had one: T-0626 puts that to the user.
And such a block's value, read from one of its own locals, could not be referred to (`DZ0413`
as the local dropped), in an expansion or out of one; the flow pass is fixed. An expansion
could already bind inside braces of its own, `{ let left = $a … }` (`tests/expand`'s
`pair!`); now it needs none.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/12-metaprogramming.md`, §12.2 to §12.4 | the rule and `max!` |
| `crates/dz_macro/src/template.rs`, `write` and `lookup` | where a capture is written into the expansion |
| `crates/dz_macro/src/matcher.rs`, `Binding` and `Captures` | what a capture holds |
| `crates/dz_parse/src/lib.rs`, `parse_expr` | an `expr` expansion's `let`s and value, read as one block |
| `crates/dz_flow/src/ties/body.rs`, `block_scope` | a block's value is not where its dying locals were |
| `tests/run/macros`, `tests/expand/hygiene.dz` | `max!` binding once, `max_twice!` not, a caller's `a` |
