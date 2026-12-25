---
id: T-1286
title: A `case` that names a constant of its block never matched
milestone: M12
status: done
kind: bug
area: resolve
filed: 2026-12-25
---

```dz
fn main() {
    const QUIT = 5
    switch 5 {
        case QUIT { println!("quit") }      // never ran
        default { println!("other") }
    }
}
```

**Valid code, another answer, and nothing said.** Seen while T-1282 was made, which would have refused it. A declaration in a
body is lifted to its module under a name no program can write, `main::QUIT`, and each use in the block is renamed
(T-0667); a bare `case` was not, since it may be a variant. Where the module had a `QUIT` too, that one was matched.

**The same in a macro of another module**: `case UP` in a `pub macro` is its own module's `UP` (§12.4), and was looked for in
the caller's, which has none, or another.

**Done** (2026-12-25): a bare label keeps, beside its name, the constant it is if it is one: what is switched on, which only
the checker knows, says which. So a variant is still found where the block has a constant or a type of its name.

## Where the code is

| What | Where |
|---|---|
| What is kept | `crates/dz_ast/src/lib.rs`, `VariantPat::constant` |
| A block's | `crates/dz_macro/src/locals.rs`, `bare_case` |
| A macro's | `crates/dz_macro/src/hygiene.rs`, `bare_case` |
| Reading it | `crates/dz_check/src/check/patterns.rs`, `case_value`; `crates/dz_resolve/src/walk.rs`, `use_case_constant` |
| Test | `tests/run/case_of_a_blocks_constant`, with a dependency for the macro |
