---
id: T-0473
title: No compound assignment for bitwise and shift operators: ^^=, &=, |=, <<=, >>=
milestone: M20
status: done
kind: design
area: language
---

**Needs the user's call** on option 1 or 2 below; whichever it is, the work after needs no
further input.

Found 2026-12-07 in an agent run that wrote a predator–prey simulation in Dazzle from a
spec (`~/Documents/llm-bench/ecosim-dz`, compared with the same program in Rust). The
spec's hash function is written `x ^= x >> 33`. The agent first wrote `^` (DZ0201 told it
xor is `^^`, which it fixed at once), then `x ^^= x >> 33`, which does not parse:

```dz
fn main() {
    let mut x: u64 = 5
    x ^^= 3      // DZ0203 expected an expression, found `=`; DZ0201 expected end of statement, found `3`
    x &= 1       // the same two errors
    x <<= 2      // the same two errors
}
```

Spec §11.1's table lists assignment as `=  +=  -=  *=  /=  %=` and nothing else, so `&=`,
`|=`, `^^=`, `<<=` and `>>=` do not exist. No decision says why; D-0131 is about overloading
the five that exist. Each missing operator gives two errors on one line, at two token
positions, and neither says the operator does not exist. The agent understood from them and
wrote `x = x ^^ (x >> 33)`, but a reader new to Dazzle sees a parse error on code that is
valid in C, C++, Rust, Zig and Odin.

**Option 1 (recommended): add them.** `&=`, `|=`, `^^=`, `<<=`, `>>=` as statements, like the
five today, on the integer types, with the shift rules of the binary operators (§11), each
an `*Assign` trait in `std/core/assign_ops.dz` overloaded on its own as D-0131 says for the
others. Bit flags and hashing are everyday code in games and embedded work, the language's
targets. This is a language change: a §21 row and §11.1's table.

**Option 2: leave them out, and say so.** A single diagnostic on the operator ("Dazzle has
no `^^=`: write `x = x ^^ y`"), with a `dz fix` that rewrites it, in place of the two
parse errors. Compiler work only.

Either way, add the case to `tests/errors/` (option 2) or to `tests/run/compound_assign`
(option 1), and to the feature matrix.

## Where the code is

| What | Where |
|---|---|
| The tokens, `PlusEq` … `PercentEq` | `crates/dz_lex/src/token.rs` (the enum, its text, and the assignment-op list near line 330), `crates/dz_lex/src/lexer.rs` (near line 726) |
| The traits for compound assignment | `crates/dz_project/src/std/core/assign_ops.dz`; their lookup in `crates/dz_check/src/check.rs` |
| Spec | §11.1 (the table), §2 (tokens), D-0131 |
| An existing run test | `tests/run/compound_assign` |

**Done 2026-12-10 (r247).** Option 1, the user's call: the five operators, on integers. Not overloaded, as the binary bitwise operators are not; a `BitAnd` family of traits for both would be a design of its own.
