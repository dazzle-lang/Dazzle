---
id: T-1218
title: A local that hides a constant was ignored in an array's length
milestone: M12
status: done
kind: bug
area: resolve
filed: 2026-12-25
---

```dz
const N: usize = 3

fn f(N: usize) -> usize {
    let a: [N]i32               // 3 elements, whatever `N` is
    return a.len + N
}
```

§5.3 says a length has the value the same expression has when the program runs. A length in a type was worked out with no
locals in scope, so a name in it was the module's constant even where every other expression around it read the local.
A `case` label and a divisor had this right (T-0949). It was so for a parameter, a later parameter's type, a closure's
parameter, a `let`, a `for`, `if let` or `switch` binding, a field in a method, a type parameter, and `xs.len` of a local
array; and for the length of a type inside another, `List<[N]i32>` and `size_of<[N]u8>()`.

**Done** (2026-12-25): such a name is refused, `DZ0501`, as it is where no constant has it: a local is not known while
compiling. One mistake is one error: resolution, which knows the locals, says it where a constant is hidden, and the
checker where none is. A block's own `const` and a type's, `Holds::N`, are found as they were.

**Chosen:** the name of an earlier parameter or a field counts in a signature too, `fn f(N: usize, a: [N]i32)`: §5.3 says
"the same expression", and it is the stricter reading.

## Where the code is

| What | Where |
|---|---|
| The refusal | `crates/dz_resolve/src/walk.rs`, `local_in_a_length`, from `resolve_head`; `in_a_length`, set in `ty` |
| A length's value | `crates/dz_check/src/constants.rs`, `array_length` |
| Tests | `tests/errors/array_length_of_a_local.dz`, `tests/run/array_length_by_name` |
