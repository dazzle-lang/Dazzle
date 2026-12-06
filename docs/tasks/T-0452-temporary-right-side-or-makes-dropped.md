---
id: T-0452
title: A temporary the right side of && or || makes is dropped outside the branch that made it
milestone: M12
status: done
kind: bug
area: codegen
---

Met in the roguelike's sim (T-0138, 2026-12-06): `let same = on == back &&
first.save_text().as_str() == second.save_text().as_str()` did not compile to C,
`'t_13' undeclared`. The smallest program:

```dz
fn word(n: i32) -> String {
    return format!("w{}", n)
}

fn main() {
    let n = 2
    let same = n == 2 && word(n).as_str() == word(2).as_str()
    println!("{}", same)
}
```

When the right side of `&&` or `||` lifts work, the C runs it in an `if` on the left side's
answer, and the `String`s it makes are declared there; but their drops stayed on the
statement's list and were emitted after the `if`, where the names are out of scope, and
where, had they been in scope, the side that skipped the right never made them.

Done: the drops the right side registers are taken off the statement's list and emitted in
the `if`, after its answer is taken. `tests/run/branch_temporaries` makes a value with a
`Drop` on the right of both, with the left side letting it run and not.

## Where the code is

| What | Where |
|---|---|
| `&&` and `||` whose right side lifts work | `crates/dz_c/src/lower.rs`, `binary` |
| A statement's temporaries and their drops | `crates/dz_c/src/lower.rs`, `stmt_drops`, `flush_stmt_drops` |
