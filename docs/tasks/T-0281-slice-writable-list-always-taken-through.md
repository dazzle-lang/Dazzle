---
id: T-0281
title: A slice of a writable List is always taken through cut_mut, so two reads of it in one parallel block conflict
milestone: M19
status: done
kind: feature
area: checker
---

Found by the aliasing matrix (T-0276) on 2026-11-28. `xs[a..b]` on a `List` (or any type
with `Slice` and `SliceMut`) is a call of `cut_mut` whenever `xs` is writable, and of `cut`
only when it is not, whatever the slice is then used for. So `&ys[0..1]` of a `let mut ys`
is a `&mut []i32`, though it is only read:

```dz
let mut ys = List<i32>()
ys.push(2)
let mut n = 0
let mut m = 0
parallel {
    count(&ys[0..1], &mut n)    // `ys.cut_mut(0, 1)`, given to a `&[]i32` parameter
    count(&ys[0..1], &mut m)    // was DZ0424: "both write `ys`"
}
```

**Done 2026-11-28, as a compiler fix; no language question after all.** The slice is made on
the block's own thread before any call starts (§22.3: every argument is evaluated first), so
`cut_mut` running there races with nothing. What a call does on another thread is what its
parameter lets it do, and `count`'s `&[]i32` only reads. The conflict check took the argument's
type, `&mut []i32`, for what the call does with it; it now takes a read-only parameter, `&T`,
`&[]T` or `const &[]T`, as a read whatever the argument's type (`record_parallel`). A generic
parameter, which may be a `&mut`, still counts as the argument does.

Which of `cut` and `cut_mut` a slice is taken through is unchanged. It still matters on one
thread only in what it kills, and `cut_mut` kills nothing, so no program is refused for it
there.

## Where the code is

| Piece | Location |
|---|---|
| The choice of `cut_mut` or `cut` | `slice_call` in `crates/dz_check/src/check.rs` (`writable`), unchanged |
| What a block's call writes | `record_parallel` in `crates/dz_flow/src/ties/body.rs`: `param_reads` |
| The cases it fixed | `block_inside_a_block` and `loop_inside_a_block` with `slice_of_another_list` and `slice_of_another_element` in `crates/dz_driver/tests/aliasing.rs` |
