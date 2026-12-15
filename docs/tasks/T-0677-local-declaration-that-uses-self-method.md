---
id: T-0677
title: A local declaration that uses Self of the method around, or a generic local function or const, is refused
milestone: M2
status: open
kind: feature
area: resolve
---

Split from T-0667 on 2026-12-15. D-0172 allows all three; T-0667 refuses them with DZ0326
("is not built yet") rather than compile them wrong. Each is a case the lifting in
`dz_macro`'s `locals.rs` cannot yet write at module level:

```dz sketch
struct Grid<T> {
    pub cells: List<T>

    pub fn first(&self) -> T? {
        fn pick(g: &Self) -> T? {       // 1. `Self` of the method around
            return g.cells.get(0)
        }
        return pick(self)
    }
}

fn spread<T: Clone>(x: T) {
    fn both<U: Clone>(a: T, b: U) {}    // 2. its own `U` and the enclosing `T`
    const N: usize = size_of<T>()       // 3. a `const` using the enclosing `T`
    both(x.clone(), 1)
}
```

**Why each is refused, and what to do.**

1. **`Self`.** Lifted to module level, `pick` is a free function, where `Self` means
   nothing. Write the enclosing type in its place while lifting: the method's owner path
   (`Grid`) and, as for any other enclosing generic, the owner's type parameters appended
   as `pick`'s (`Grid<T>`). The pass knows the owner: `owners` and `floors` in `Hoist` are
   what `check_self` compares today. A `Self` inside a local `impl` stays, since it means
   the local type there.
2. **A local function with type parameters of its own that also uses the enclosing ones.**
   Its uses are rewritten with the enclosing parameters appended as type arguments
   (`rename`, when `own == 0` or the use already writes its own). A use that leaves its
   own to inference, `both(x.clone(), 1)`, cannot be given only the trailing ones: Dazzle
   has no partial type arguments. Two ways, the first preferred: mark the appended
   parameters as implied (a flag on the lifted `GenericParam`, or a list on the lifted
   item), and have the checker fill them from the call site's own parameters of the same
   name before inferring the rest; or refuse only the uses that leave the own ones to
   inference. Either way the spelled-out use, `both<i32>(…)`, already works.
3. **A `const` using the enclosing type parameters.** A module-level `const` has no type
   parameters (spec §7), so it cannot be lifted as it is. Either lift it as a generic
   `const` the checker evaluates per instance, which no `const` does yet, or leave it in
   its body as an immutable `let` evaluated once per call, when its value needs no constant
   context (an array length does). Ask the user which, since a `const` evaluated at run
   time is not what §7 promises.

**Done when** the three samples above compile and run in `tests/run/local_declarations`,
`tests/errors/local_declaration_uses_self_of_method.dz` is turned into a run case (or
removed, with `DZ0326` kept for T-0675's captures), and DZ0326's explanation
(`crates/dz_diag/explain/resolve.md`) says only what is still refused.

| What | Where |
|---|---|
| The lifting | `crates/dz_macro/src/locals.rs`: `hoist`, the `stmts` hook (refusals and `added`), `rename`, `check_self` |
| The refusal code | `crates/dz_diag/src/codes.rs`: `LOCAL_DECL_NOT_BUILT` (DZ0326) |
| Its explanation | `crates/dz_diag/explain/resolve.md`, `## DZ0326` |
| Inferring type arguments at a call | `crates/dz_check/src/` (where a call's generic arguments are inferred) |
| The rules | `docs/decisions/D-0172-declarations-inside-function-body.md`, spec §7.9 |
