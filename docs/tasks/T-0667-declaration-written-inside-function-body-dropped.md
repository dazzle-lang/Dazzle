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

**What to do.** One diagnostic at the declaration, with a new code in the parser's range
(`crates/dz_diag/src/codes.rs`): "a declaration goes at module level, not inside a function",
and help that says to move it out. Keep the AST node, so the lexer and parser still never bail.
Add a `tests/errors/` program for it, with its code in `// expect:`. Whether a body may one day
declare a local type or function is the user's call, and not part of this fix.

| What | Where |
|---|---|
| The statement | `crates/dz_ast/src/lib.rs`: `StmtKind::Item` |
| Parsed as a statement | `crates/dz_parse/src/` (where a block's statements are parsed) |
| Walked by the resolver | `crates/dz_resolve/src/walk.rs`: `StmtKind::Item` |
| Dropped by the checker | `crates/dz_check/src/check.rs`: `StmtKind::Item(_) \| StmtKind::Error => hir::StmtKind::Error` |
| The grammar | `docs/spec/20-appendix-grammar-sketch.md`, "Statements" |
