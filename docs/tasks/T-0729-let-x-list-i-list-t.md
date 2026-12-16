---
id: T-0729
title: let x = list[i] of a List<T?> wraps the element's address as a T? (wrong value, C warning)
milestone: none
status: done
kind: bug
area: backend
---

Found adding animations to the cgltf binding (`dazzle-lang/cgltf`, 2026-12-16): a pose's
parents, `List<usize?>`, walked with `let mut at = m_parents[node]`, gave an index of 12811760
into a list of five. Safe code computes a wrong value, and the generated C is not
warning-clean (invariant 7): gcc says "assignment makes integer from pointer without a cast".

```dz
fn main() {
    let mut xs = List<usize?>()
    xs.push(none)
    xs.push(7)
    let a = xs[0]
    let mut b = xs[1]
    println!("{} {}", a == none, b == 7)   // prints "false false"; should be "true true"
}
```

The C it emits for `let a = xs[0]` wraps the pointer `Index::index` returns, not the
element it points at:

```c
opt_usize a = (opt_usize){ .has = true, .value = std_List_1_opt_usize__Index_usize__index(recv, 0, &loc) };
```

Only an un-annotated `let` is wrong. `let c: usize? = xs[1]`, `d = xs[1]` into a `usize?`
declared before, and `if let v = xs[1]` are all right, so the binding's type and the
initializer's disagree only where the `let` takes its type from the initializer: the
initializer's type reaches `coerce` as the place's reference type rather than as `usize?`,
and the arm for `T` into `T?` (which lets an optional through only when its mangled name is
the target's inner one, for `List<String?>::pop`) wraps it a second time.

The fix belongs where that type comes from rather than in `coerce`'s guard: find why an
un-annotated `let` records a coercion from the index expression's place type, and add a
`tests/run` program of each form above, `let`, typed `let`, assignment and `if let`, for a
`List<T?>` of a primitive and of a struct, and for a `Map` value of an optional type.

## Done (2026-12-16)

The type is not wrong where it comes from: an index into a container is a call to
`Index::index`, typed `&T`, and `coerce`'s last arm reads a reference where its `T` is
wanted, which is how `let x = xs[i]` on a `List<usize>` copies. The arm for `T` into `T?`
came before it and took the `&usize?` for a value to wrap, since a reference is no optional.
`coerce` now has an arm first for a reference to exactly the optional wanted, which reads
it. A typed `let`, an assignment and `if let` were right already.

`tests/run/optional_index`: `let`, `let mut`, a typed `let`, an assignment and `if let` on a
`List<usize?>`, `let` and a typed `let` on a `List<Point?>`, and `let` on a `Deque<i32?>`;
before the fix the struct's printed garbage and the deque's compared wrong too. A `Map` has no
`Index`, so it has no such read. `cargo test -p dz_c -p dz` passes.

## Where the code is

| What | Where |
|------|-------|
| The arm that wraps `T` into `T?`, and the one before it that reads a reference | `crates/dz_c/src/lower.rs`, `fn coerce`, `Ty::Optional` (about line 3390) |
| The reproduction | the program above; `dz run` it |
| The workaround the binding uses | `dazzle-lang/cgltf`, `src/animation.dz`, `Pose::world_transform`: assigns into a `usize?` declared first |
