---
id: T-0325
title: A large type's methods cannot be written in more than one file: impl World { … }
milestone: M20
status: done
kind: design
area: language
---

**Done 2026-11-30**, as the user decided it (D-0139, r180): `impl World { … }` in any file
of the struct's module, its methods the struct's own and seeing all it sees, plain methods
only, a generic struct's block repeating its parameters. Another module extends a type
through a trait, as before.

## Where the code is

| Piece | Where |
|---|---|
| `impl World {` parsed: an `ImplDecl` with `inherent` and no trait | `parse_impl`, `crates/dz_parse/src/item.rs` |
| Each block's methods copied into its struct, marked with their file (`Member::file`), and the rules (`DZ0320` to `DZ0323`) | `join_methods`, `crates/dz_resolve/src/methods.rs`; called by the driver before resolution and by each test pipeline that resolves on its own |
| The block walked in its own file, the struct's walk skipping the copies; a bare call to the struct's method helped as in its body (`MemberSymbol::takes_self`) | `ItemKind::Impl` and `members`, `crates/dz_resolve/src/walk.rs` |
| Each copy collected and checked with its own file current; `StructSig::method_files` for what reports at a method | `collect_struct`, `crates/dz_check/src/lib.rs`; `check_members`, `report_duplicate_methods`, `crates/dz_check/src/check.rs` |
| Outline and go-to-definition in the block's file | `members` and `methods_of`, `crates/dz_lsp/src/ide.rs` |
| The formatter and `dz parse` print `impl World {` | `crates/dz_fmt/src/lib.rs`, `crates/dz_ast/src/dump.rs` |
| Tests | `tests/run/impl_blocks` (three files, a generic struct, `#[inline]`), `tests/workspace/typed/src/impl_blocks.dz`, `explain/resolve.md`'s DZ0320 to DZ0323, `a_method_in_an_impl_block_is_found_in_its_own_file` in `crates/dz_lsp/tests/ide.rs` |

Row 9 of [T-0308](T-0308-dz-fix-writes-clauses-one-call.md), the one row of its table that
is a question and not a fix, split off 2026-11-30 when the rest was done. **The user's
call**: a language change, a §21 row if it is wanted.

**What was met.** The roguelike's `World` has rules that fill five files
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)). A struct's methods are written in
its body (spec §7.3), and `impl World { … }` with no trait is a habit from Rust that
[T-0059](T-0059-diagnostics-for-habits-from-rust-c.md) lists as refused. So the rules of a
large type became free functions taking `world: &mut World`, as `examples/ecs` writes its
systems. No error was met, since it was not tried.

**What it costs today.** Nothing a program cannot write. A free function sees only what is
`pub` or `pub(module)`, so the fields those rules touch are wider than a method would need;
it is called `step(&mut world)` and not `world.step()`; and inside a method that calls one,
`self` is passed as `&mut self` (T-0308's row 4, which has a help now).

**The review's lean** (2026-11-29): `impl World { … }` in another file of the same module
only, so a type is still read in one module and its fields stay as private as they were.
The largest of T-0308's rows.

**What it would decide.** Whether a type's methods may be written outside its body at all;
if so, where (the same module, or anywhere that can name it); what such a method sees
(private fields, as a method in the body does, or only what the file could see anyway); and
whether a constructor, `drop` or `clone` may be written there, or only plain methods. Then
[T-0059](T-0059-diagnostics-for-habits-from-rust-c.md)'s message for `impl Foo { … }`
changes with it.
