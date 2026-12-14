---
id: T-0638
title: An error passed on with `or return` from a call placed on the heap is never freed
milestone: none
status: done
kind: bug
area: backend
---

Found growing the roguelike (T-0138, 2026-12-13): `tests/run/roguelike_sim` leaked seven
allocations under `dz run --track-memory`, so `every_program_frees_everything_it_allocates`
failed from T-0138's powers commit (`ff5991aa`) on. Safe code that leaks is the compiler's.

`read_formula` in `examples/roguelike/game/src/powers.dz` is `!-> Formula`, and a
`Formula` holds a `Box<Expr>`. It calls `read_sum(&mut r) !-> Box<Expr>`, which calls
`read_product` and `read_factor` the same way, and passes their error on:

```dz
pub fn read_formula(text: &str, where_: &str, shift: usize) !-> Formula {
    let mut r = Reader{ text: String(text), where_: String(where_), shift: shift }
    let root = read_sum(&mut r) or return
    …
    return Formula(root, String(text.trim()))
}
```

A program that reads a formula `read_factor` refuses, and catches the error, leaks the
error's message:

```dz
// dazzle.toml: rogue = { path = ".../examples/roguelike/game", open = true }
fn main() {
    let f = read_formula("3d0", "sim", 0) or { e ->
        println!("refused: {}", e.message)
        return
    }
    println!("read: {}", f.text)
}
```

```
refused: sim, column 4: 3d0 is no dice
leak: 40 bytes allocated at .../game/src/powers.dz:374
1 allocations leaked, 40 bytes
```

An error `read_formula` makes itself (`"level level"`) does not leak. The C shows why:
`read_formula` gives `read_sum` the heap as its result's allocator, since `root` goes into
the `Formula` it returns, and the error `read_sum` makes is placed with that allocator too.
`or return` hands that error up unchanged, and the caller that catches it placed the error
in its own region, which it frees whole and does not free the heap's.

```c
std_Box_1_rogue_Expr root;
if (rogue__read_sum__o(&r, (std_Allocator__dyn){ (void*)std_Allocators__Global() }, &root, dz_err)) {
} else {
    dz_drop__std_ScopeArena(&dz_region6);
    return false;
}
```

A program of the same shape in one module, `factor !-> Box<i32>` passed on by `formula
!-> Formula{ root: Box<i32>, … }` and caught in `main`, did not leak; nor did it with
`&mut Reader`, a union in the box, or a `continue` in the catching block. So either the
module boundary or the recursion through `read_sum`, `read_product` and `read_factor`
matters, and the case above, against the game as T-0138 left it before the workaround, is
the smallest known.

The game now catches the error and makes a new one, `or { e -> return error("{}",
e.message) }`, which frees the first where it is caught; its comment names this task.

**Fixed (2026-12-14).** `or return` already moves an error's message into the body's own
result placement before handing it on (T-0617), but only when the failed call was placed in
memory the body frees (`placed_here`). A call placed nowhere is on the heap, and so is its
error, while the caller keeps errors where it placed this body's call, a region it frees
whole. The rehome is now asked by `error_elsewhere`: anywhere but this body's own result
placement, the heap included, while regions are on. `read_sum`'s refusal reaches `main`
in `main`'s region. The cost is a copy of the message on the error's path only. The game's
`read_formula` is `read_sum(&mut r) or return` again, and the roguelike sim, which reads
formulas it refuses, holds it under `every_program_frees_everything_it_allocates`: 3
allocations leaked without the fix. A body that takes no result placement, a closure's,
keeps its errors on the heap as its caller does, so the heap case is left alone there, and a
rehome it does make copies into the heap (`fallible_fn_values` caught the first try).
`bench_ab.py --instructions`, clang, Linux: every program 1.0000x in instructions, time within
noise (largest 1.014x, `ecs_frames kept lent`, at the same instruction count). Not measured on
Windows.

## Where the code is

| What | Where |
|---|---|
| A call's result allocator, `dz_result`, chosen by where its value goes | placement in `crates/dz_flow`; the `(std_Allocator__dyn){ … Global() }` argument in `crates/dz_c/src/lower.rs` |
| An error made with `error(…)` placed with the body's `dz_result` | `return_result` and the `error` lowering in `crates/dz_c/src/lower.rs` |
| `or return` passing a callee's `dz_err` on, its message moved first when it is elsewhere | `error_elsewhere`, `rehome_error` and `or_failure` in `crates/dz_c/src/lower.rs` |
