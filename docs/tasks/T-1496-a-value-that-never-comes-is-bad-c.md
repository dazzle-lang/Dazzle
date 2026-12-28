---
id: T-1496
title: A panic!, a return or a block that ends in one, where a value is wanted, does not build as C
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-28
---

Found 2026-12-28 by the audit, from a program with one token changed (`&return t`), then by putting each expression that never gives a
value in each place that takes one. `dz check` accepts them, as it should, since such an expression fits any type; the C compiler does not:

```dz
struct Save { pub slot: i32 }

fn load(n: i32) -> i32 { return n }

fn main() {
    let s = Save{ slot: panic!("not written yet") }    // initializing 'int32_t' with an expression of incompatible type 'void'
    let n = load(panic!("not written yet"))            // passing 'void' to parameter of incompatible type 'int32_t'
    let x = panic!("not written yet")                  // variable has incomplete type 'void'
}
```

A `panic!` that stands for what is not written yet is how a person meets it. Of 183 such programs that `dz check` accepts, some 115 did
not build, alike with clang and the bundled TCC. What never comes was `panic!(…)`, `return 7`, `{ return 7 }` and an `if` whose branches
both return.

| Where | What happens |
|---|---|
| `let a = @`, `&@`, `let a = &@` | `void a` is declared |
| `f(@)`, `S{ a: @ }`, `U::A{ n: @ }`, `[@, 1]`, `xs[@]`, `x = @`, `x += @`, `-@`, `1 + @`, `@ + 1`, `@ as i64`, `0..@` | a `void` value where an `int32_t` is wanted. `return 7` alone passes here where the type is a number, for it is written `0`, and not where it is a `String` |
| `(1, @)` | the tuple's C type has a field of type `void` |
| `(return 7).a`, `format!("{}", return 7)`, `for i in return 7` | `DZ0801`, "the C backend does not build this yet" |

Right already: `x or panic!(…)`, `x or return`, a branch of an `if` or a `switch` whose others give a value, a statement of its own.

**Done 2026-12-28.** `Lower::expr` writes the expression and marks its statement list `Stmt::Unreached`: nothing more of
the statement is lowered or written, since what would take the value never runs, and what came before it already was written,
in order. The mark is not C: `Lower::push` drops what comes after it, and a list that ends with it counts as one that jumps.
In the checker, a member, a call or a `for` over what never comes is that expression itself, and a formatting macro given one
evaluates the arguments up to it. The types were no trouble, since the tuple or call that would name `void` is not written.
`tests/run/never_where_a_value_is_wanted`; 384 programs, each of six such expressions in each of 64 places, build without a
warning and stop where they should.

## Where the code is

| What | Where |
|---|---|
| an expression lowered, and what `return` and a block of type `!` give, the text `0` | `expr`, `expr_value` in `crates/dz_c/src/lower/exprs.rs` |
| statements written | `push`, `temp_of` in `crates/dz_c/src/lower.rs`; `ends_in_jump`, `end_of_body` in `lower/scopes.rs` |
| a `let` | `let_stmt` in `crates/dz_c/src/lower/stmts.rs` |
| `void` for `Ty::Never` | `c_ty_of` in `crates/dz_c/src/types.rs` |
