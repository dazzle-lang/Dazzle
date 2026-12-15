---
id: T-0667
title: A declaration written inside a function body is dropped without an error
milestone: M2
status: done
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

## Done (2026-12-15)

**How it is built.** Not in the resolver, checker and back end one by one, as the parts
above planned, but by one pass that runs before resolution: `dz_macro::hoist`
(`crates/dz_macro/src/locals.rs`), after macros are expanded and `#if` is stripped, and
before methods are joined to their types. It lifts each local declaration to its module
under a name no program can write, `main::Parsed` for `Parsed` in `main` (`main::2::Parsed`
for a second of that name in one function), renames every use the block's scopes reach, and
leaves the rest of the pipeline unchanged: the resolver, checker, `dz_flow`, `dz_mono` and
`dz_c` see a module-level declaration. So every check a declaration gets runs on it (the
DZ0517 of the sample above), each instance of a generic function gets its own (part 4), and
the C name is `app_main__Parsed`. Lifting is the design D-0172 rules 1 to 3 and 5 to 7 ask
for, done once rather than in five crates. Nothing in the language changes from D-0172.

- **Where it is seen** (rule 2): the pass gives each block a scope of its declarations
  before its statements, so a declaration is seen above its line, and two local functions
  may call each other.
- **The enclosing function's type parameters** (rule 5): a local declaration that uses `T`
  of the function around it is lifted with `T` added to its own parameters, worked out to a
  fixed point (a local `Pair` that uses `T`, and a local function that uses `Pair`, both
  take it), and every use is given `T` as an argument. An `impl` takes its type's.
- **Refused where it is written, DZ0325** (rule 3): a `trait`, `static`, `macro`, or `extern
  fn` in a body, a `pub` on a local, and an `impl` for a type not of the same block. A
  `#[test]` or `#[bench]` on a local function is DZ0315, as before
  (`tests/errors/attribute_test_inside_a_body.dz`), now said by this pass.
- **Two of a name in one block**, or a local and a `let` of one name, is DZ0306, the
  module's duplicate code. An inner block's declaration hides an outer one.
- **Names as written** (rule 7): a diagnostic about a lifted declaration says `Parsed`, not
  `main::Parsed` (`dz_macro::show_as_written`, run before the driver's dedup, so a mistake
  in a bound copied onto a local is said once), and the checker prints the written name in
  types (`dz_resolve::shown`).

**Not built, DZ0326, each with its task.** Captures (rule 4): a local function that uses a
local, a parameter or `self` of the function around it, split into T-0675 with the design
(lifting with a pointer per capture). `Self` of the method around, a local function with
type parameters of its own that also uses the enclosing ones, and a local `const` using the
enclosing ones, split into T-0677. Each refusal says it is not built yet and what to write
for now, and `dz explain DZ0326` has a wrong and a right program.

**Tested.**

- `tests/run/local_declarations`: a local struct with a method, an `impl Format`, `Eq` and
  `Ord`, sorted in a `List`; a local enum and const; mutual recursion used above its
  declaration; a local hiding a module's and an outer block's; a bare field read inside a
  local method, which is no capture; and a generic function's local `Pair<T>` at three types.
- `tests/errors/`: `local_trait_in_a_body`, `local_declaration_is_not_pub`,
  `local_impl_for_a_module_type` (DZ0325), `local_declared_twice_in_a_block`,
  `local_and_let_of_one_name` (DZ0306), `local_struct_not_seen_outside` (DZ0301),
  `local_struct_is_checked` (DZ0517), `local_function_captures`,
  `local_declaration_uses_self_of_method` (DZ0326).
- `typed/src/local_declarations.dz` and `typeerrors`' `local_struct_mistake`.
- The feature matrix has a `local_function` context: every construct and mistake in it is
  also tried inside a function declared in a body.
- Spec §7.9's sample, through the doc examples test.

| What | Where |
|---|---|
| The statement | `crates/dz_ast/src/lib.rs`: `StmtKind::Item`; `SourceFileAst::has_local_items` says a file has one |
| The lifting | `crates/dz_macro/src/locals.rs`: `hoist`, `show_as_written` |
| The walk's scope hooks | `crates/dz_macro/src/walk.rs`: `open`, `close`, `item_enter`, `item_exit`, `fn_enter`, `fn_exit`, `self_type` |
| Where it runs | `crates/dz_driver/src/lib.rs`, after the second `#if` strip; `crates/dz_check/tests/check.rs` the same |
| The written name in types | `crates/dz_resolve/src/lib.rs`: `shown`; `crates/dz_check/src/lib.rs`: `type_name_at` |
| The codes | `crates/dz_diag/src/codes.rs`: `LOCAL_DECL_KIND` (DZ0325), `LOCAL_DECL_NOT_BUILT` (DZ0326); `explain/resolve.md` |
| The rule | spec §7.9 |
| Parsed as a statement | `crates/dz_parse/src/` (where a block's statements are parsed) |
| Walked by the resolver | `crates/dz_resolve/src/walk.rs`: `StmtKind::Item` |
| Dropped by the checker | `crates/dz_check/src/check.rs`: `StmtKind::Item(_) \| StmtKind::Error => hir::StmtKind::Error` |
| The design | `docs/decisions/D-0172-declarations-inside-function-body.md` |
| The grammar | `docs/spec/20-appendix-grammar-sketch.md`, "Statements" |
