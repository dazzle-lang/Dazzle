---
id: T-0767
title: A reference to a temporary, `s = &[1, 2]` in an inner block, outlives the block
milestone: M3
status: done
kind: bug
area: flow
---

Found 2026-12-21 writing T-0764. Safe code keeps a view of a value whose storage is gone, and
nothing refuses it:

```dz
fn main() {
    let a: [2]i32 = [7, 8]
    let mut s: &[]i32 = &a
    if a[0] == 7 {
        s = &[1, 2]          // accepted; `s = [1, 2]` is DZ0507
    }
    println!("{}", s[0])     // reads an array whose C block has ended
}
```

The C keeps the array in the inner block, `arr2_i32 held_1`, and `s` points into it after the
block. It printed `1` on Windows, by luck. The same is accepted:

- with a call, `s = &make()`, where `make` returns a `[2]i32`;
- by copy, `let t: &[]i32 = &[1, 2]` in the inner block, then `s = t`;
- by return, `fn g(a: &[]i32) -> &[]i32 in a { return &[1, 2] }`, whose result is in `g`'s
  own frame.

With the array bound first, `let b: [2]i32 = [1, 2]` and `s = &b`, it is `DZ0413`, as it should
be. An array is not special: any value that needs no drop is let through the same way.

**The rule is settled**: a reference to a value that is no place refers to a temporary that
lives to the end of the enclosing block (spec §14.2, §6.5). What is missing is the check. In
`dz_flow`'s ties, `&` of such a value gives a `Value` with no view and `exact` set, on the
reasoning that it is "passed on and never kept, which DZ0407 refuses"; DZ0407 looks only at
views taken *through* a temporary, never at `&temporary` itself.

**What it would take.** Give the temporary a place of its own that dies with its block, as a
`let` has. `block_scope` ends each local with `Exit::Drop`, which already marks views dead, so
`&make()` needs an `Origin` at a made-up local pushed on the current scope. A made-up local has
to be safe where a body's locals are looked up by id (`self.body.local(…)`, 45 places in
`body.rs` and 14 in `report.rs`), and named in the diagnostic: "a temporary". Making it a real
local in the HIR is simpler to walk, but shifts the ids in `hir_typed`'s snapshot and adds a
local `dz_c` must not declare.

`let s: &[]i32 = &[1, 2]` used in its own block is sound, by §14.2, and must stay accepted.
T-0582's note that `&[1u8, 2]` "stays refused" was not so when it was written:
`reject_temporary_slice` returns early on a value whose type is a reference.

## Where the code is

| What | Where |
|---|---|
| `&` in the ties walk, and the comment that is wrong | `crates/dz_flow/src/ties/body.rs`, the `ExprKind::Ref` arm of `expr` |
| a block ending its locals | `crates/dz_flow/src/ties/body.rs`, `block_scope`, `Exit::Drop` |
| made-up locals that already exist (a loop's, a static's) | `crates/dz_flow/src/ties/body.rs`, `loops`; `ties.rs`, `static_of` |
| how the C holds it | `crates/dz_c/src/lower.rs`, `held` |
| the bare literal's check | `crates/dz_check/src/check.rs`, `reject_temporary_slice` |

## Done (2026-12-21, r305)

`crates/dz_flow/src/ties/held.rs` gives each such temporary a local, on a copy of the body
that only the ties check and its reports see, and `body.rs` ends it with the block its
statement is in, as `dz_c`'s `held` does. All the forms above are `DZ0413`, and so are one
pushed into a list, one kept by a view struct, one deferred and one read in the next pass of a
loop. The tests are `tests/errors/temporary_*.dz`, and `tests/run/literal_slices` for the
sound uses. `let s: &[]i32 = &[1, 2]` used in its block stays accepted.

Left: a constant array of anything but literals, which the C builds at each use (T-0769).
