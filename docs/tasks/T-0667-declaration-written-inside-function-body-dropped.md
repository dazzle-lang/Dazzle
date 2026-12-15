---
id: T-0667
title: A declaration written inside a function body is dropped without an error
milestone: M2
status: open
kind: bug
area: parser
---

Found on 2026-12-15 by T-0608, checking a spec sample that declared a `struct` after its
statements.

```dz sketch
fn main() {
    struct Parsed {
        words: List<&str>        // a view in a plain struct: DZ0517 at module level
    }
    let p = Parsed{ words: List<&str>() }   // DZ0301: cannot find type `Parsed`
}
```

`dz check` gives only the DZ0301. The `struct` is not refused where it is written, and none of
the checks a declaration gets (here DZ0517) run on it. The spec's grammar (§20, "Statements")
has no declaration among a block's statements, so the program is invalid, but the error points
at the use, which is not the mistake, or at nothing at all when the declaration is never used.

**What happens.** The parser accepts a declaration as a statement (`StmtKind::Item`, "a
declaration nested inside a body"), the resolver walks it (`dz_resolve`'s `walk.rs`,
`StmtKind::Item(item) => self.item(item)`), and the checker lowers it to
`hir::StmtKind::Error` with no diagnostic (`dz_check`'s `check.rs`). The AST keeps it so the
editor's outline and the formatter see what was written (invariant 1).

**What to do.** Build D-0172 (decided 2026-12-15, the user's call): a body may declare
`fn`, `struct`, `view struct`, `union`, `enum`, `const`, and `impl` for a type of its own
block, seen anywhere in that block; a local function may use the enclosing function's
locals, borrowing them at each call as if they were arguments; local declarations are per
instance of a generic function. The rest is an error at the declaration, with a new code,
saying to move it to module level. With it, the spec: §7 (a section on local declarations,
appended, and §7.8's note on how a local function differs from a closure), §20's
`statement` rule, §12.5's "or in a body" kept, a §21 row and a revision bump.

Parts, each tested where it lands:

1. The resolver gives each block a scope of its local declarations, entered before its
   statements, so a declaration is seen above its line.
2. The checker checks a local declaration where it is written, with the enclosing
   function's generic parameters in scope, and works out a local function's captures from
   use, transitively through the local functions it calls.
3. `dz_flow` checks a call to a capturing function as a call passing `&` or `&mut` of each
   capture, and a local function turned into a `view fn` as a closure (§7.8); `parallel`
   (§22.7) checks captures as arguments.
4. `dz_mono` and `dz_c`: a local declaration is emitted once per instance of its function,
   named `<module>_<function>__<Name>`; a capturing function takes a pointer per capture.
5. Tests: a `tests/run/local_declarations` program (a local struct with an `impl Format`,
   sorted in a `List`; a capturing function called after a `push`; mutual recursion; a
   generic function's local `Pair<T>`), `tests/errors/` programs for each refusal, a
   `typed/` and `typeerrors/` pair, and a `feature_matrix` context of a function body if it
   has none.

| What | Where |
|---|---|
| The statement | `crates/dz_ast/src/lib.rs`: `StmtKind::Item` |
| Parsed as a statement | `crates/dz_parse/src/` (where a block's statements are parsed) |
| Walked by the resolver | `crates/dz_resolve/src/walk.rs`: `StmtKind::Item` |
| Dropped by the checker | `crates/dz_check/src/check.rs`: `StmtKind::Item(_) \| StmtKind::Error => hir::StmtKind::Error` |
| The design | `docs/decisions/D-0172-declarations-inside-function-body.md` |
| The grammar | `docs/spec/20-appendix-grammar-sketch.md`, "Statements" |
