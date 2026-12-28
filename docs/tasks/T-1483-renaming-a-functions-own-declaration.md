---
id: T-1483
title: Renaming a `const` or type declared in a function leaves its uses, and the program means something else
milestone: M22
status: done
kind: bug
area: tools
filed: 2026-12-27
---

Found 2026-12-27 by renaming at random in every program of `tests/run` and running the result. `dz rename` of the inner `N`
to `few` changed the declaration alone, and said so as if all were well:

```dz
const N: usize = 3

fn main() {
    const N: usize = 2            // renamed
    let a: [N]i32                 // not renamed, and now the module's `N`
    println!("{}", a.len)         // 3, where it was 2
}
```

So for a `struct`, `union` or `enum` of a body wherever it is written as a type, `let x: Inner`, `List<Inner>`, `Inner?`, or heads a
path, `Mode::A`. Where the module has no declaration of the name, the rename was refused, since the renamed program had an
error. `dz query references`, go to definition and hover gave the module's declaration, or none.

**Done** (2026-12-27): lifting a body's declarations to their module (D-0172) says where each use is written and which
declaration it was given, and the editor's queries ask that before the module's names.

**Not done:** completion in a body does not offer the body's own types after `::`.

## Where the code is

| What | Where |
|---|---|
| the uses, recorded | `Lifted::uses`, filled by `rename` in `crates/dz_macro/src/locals.rs`; `Analysis::local_uses` |
| asked | `path_ref` in `crates/dz_lsp/src/ide/refs.rs`; `name` in `crates/dz_lsp/src/ide.rs` |
| the test | `a_body_s_own_declarations_are_renamed_whole` in `crates/dz_lsp/tests/ide.rs` |
