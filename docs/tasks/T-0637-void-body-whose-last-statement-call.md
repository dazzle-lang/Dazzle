---
id: T-0637
title: A `!-> void` body whose last statement is a call returning a value writes `*dz_out`, which it has not got
milestone: none
status: done
kind: bug
area: backend
---

Found growing the roguelike (T-0138, 2026-12-13). A fallible function with no value whose
last statement is a call that returns one, its result unused, checks clean, but the C it
becomes writes that result to `*dz_out` in its out form (`f__o`), which takes only
`dz_err`, and the C compiler refuses it: a C error in generated code, which invariant 7
says is always the compiler's.

```dz
fn seven() -> i32 {
    return 7
}

fn last(fail: bool) !-> void {
    if fail {
        return error("no")
    }
    seven()
}

fn main() {
    last(false) or { e -> println!("{}", e.message) }
    println!("done")
}
```

```
main.dz: In function 'voidout__last__o':
main.dz:9:6: error: 'dz_out' undeclared (first use in this function)
```

The same call as any statement but the last, or behind `let _ =`, compiles. So the last
statement is taken as the body's value, which a body of `void` has not got: either the
checker gives it a value it should not, or the backend writes a value a `void` body
returns. The game met it with `COUNT.add(1)` on an `Atomic` ending `save_fame`, and writes
`let _ = FAME_WRITTEN.add(1)` there, naming this task.

**Fixed (2026-12-14).** The backend, not the checker: a block lowered into the function's
return took its last expression as the body's value whatever the function returns. In a
function returning `void`, a last expression with a value is now a statement whose value is
dropped, and a `!-> void` body then ends in its success, as one ending in a statement does. A
constant's, a default's or a static's body is left alone: its root is its value, though its
`ret` reads `void` (`Lower::value_body`, which the first try missed, and `std`'s constants
stopped returning). `tests/run/void_ends_in_a_value` holds a `!-> void`, a plain `void` and
an `if` whose arms end so; the game's `save_fame` ends in `FAME_WRITTEN.add(1)` again.

## Where the code is

| What | Where |
|---|---|
| A `!->` body's out form: `dz_out` is a parameter only when the body has a value (`has_value`) | `crates/dz_c/src/lower.rs`, the function that builds the prototype, near `params.push(format!("{c}* {OUT_VALUE}"))` |
| Returning from a `!->` body in the out form: writes `*dz_out` unless `is_error`, without asking whether the body has a value | `return_result`, `crates/dz_c/src/lower.rs` |
| Where a body's last expression becomes its return, and `discarded`, where it does not | the callers of `return_result` in `crates/dz_c/src/lower.rs`; and what the checker makes of a block's last expression, `crates/dz_check/src/` |
