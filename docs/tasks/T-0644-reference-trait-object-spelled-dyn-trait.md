---
id: T-0644
title: A reference to a trait object is spelled &dyn Trait
milestone: none
status: open
kind: feature
area: language
---

`&Drawable` is a fat pointer, two words, and `&Sprite` is one, yet the two are spelled the
same: only the declaration of the name says which. Spec §7.6 answers it with "the editor
shows which is which on hover". A reader of the code, a review on GitHub or a diff has no
editor. Rust spelled it `&Trait` until its 2018 edition and moved to `&dyn Trait` for this
reason. The user agreed on 2026-12-14, after a review of the docs on r/Compilers raised it
("Rust deprecated &Trait in 2018 edition in favour of explicit &dyn Trait").

## What is agreed

A reference or pointer to a trait object names it with `dyn`: `&dyn Drawable`, `&mut dyn
Drawable`, `^dyn Drawable`, `^mut dyn Drawable`. The bare form, a trait named where a type is
wanted, becomes an error with a fix, and `dz fix` rewrites it. `dyn` becomes a reserved
keyword (§2.7). This is a language change: a §21 row, §7.6's text, the grammar (§20), and
D-0006 gets a "revised since" line.

## Settled (2026-12-14, the user's calls, each as recommended below)

1. **`own ^mut dyn Trait`, `Box<dyn Trait>` and `Rc<dyn Trait>`.** Found on 2026-12-14:
   the checker accepts `Box<Shape>`, `Rc<Shape>`, `own ^mut Shape`, `^Shape`, `(&Shape)?`
   and `List<&Shape>` as types with no diagnostic, but nothing converts into a `Box<Shape>`
   or an `Rc<Shape>` (`DZ0501`, "expected `Box<Shape>`, found `Box<Sq>`") and they have no
   methods (`DZ0520`). Owned trait objects are deferred (§14.5, D-0062, D-0064; T-0246
   built `TypeMap` without them), so accepting the type is a hole of its own. A `Box` of an
   abstract *base*, a struct, works (T-0246) and is not touched by `dyn`. Recommended:
   pointers and references take `dyn` (`own ^mut dyn T` with them); `Box<dyn T>` and
   `Rc<dyn T>` are refused as not built yet, as §14.5 says, and spelled with `dyn` when
   they are; `Box<T>` with a bare trait is the same missing-`dyn` error. **The user: "Refuse
   them for now".** *That refusal is built (T-1202, 2026-12-24)*, for the spelling there is today:
   `Box<Shape>`, `Rc<Shape>` and `Weak<Shape>` are `DZ0801`, and a trait held by value anywhere else
   `DZ0545`. The rest of this task is open.
2. **`^mut Allocator`** is one word, not two (D-0103). It is `std`'s alone since r251, so no
   program writes it (29 places in `std`). Spell it `^mut dyn Allocator` for consistency,
   though it is not fat, or leave it bare as `std`'s one exception? Recommended: `dyn` there
   too, so the rule has no exception: `dyn` means "called through a table", and how many
   words that takes is the layout's business, which hover shows (T-0071). D-0103 keeps its
   layout exception. **The user: `^mut dyn Allocator`.**
3. **The fix's code**: `DZ0924`, the next free one (`DZ05xx` is full), for a trait named
   where a type is wanted without `dyn`; certain fix, inserting `dyn `.

## Where the code is

| Where | What |
|---|---|
| `crates/dz_lex/src/token.rs`, the keyword table (`"own" => Own`, line ~424) | add `dyn` |
| `crates/dz_parse/src/ty.rs`, `parse_type` | parse `dyn Path` after `&`, `&mut`, `^`, `^mut` |
| `crates/dz_ast` | the type node gains a `dyn` flag; `dump` prints it |
| `crates/dz_check/src/check/coerce.rs` and the files beside it, whose comments name trait objects | where a trait named as a type is accepted; refuse the bare form, accept the `dyn` one |
| `crates/dz_c/src/dyns.rs`, `trait_object` | recognises a pointer to a trait by the symbol's kind; unchanged if the HIR keeps `Ty::Ref { inner: Named(trait) }` |
| `crates/dz_fmt` | prints `dyn` |
| `crates/dz_project/src/std/**` | every `&Trait` in `std` (`Format`, `Allocator`, …) |
| `tests/errors/`, `tests/workspace/typed/src/typed.dz`, `tests/run/loops`, `tests/run/switching`, `examples/` | uses of the bare form; `dz fix` them, and a `typeerrors/` case for the refusal |
| `crates/dz_check/tests/snapshots/check__hir_typed.snap` | `std`'s bodies, printed |
| `docs/spec/07-declarations.md` §7.6, `02-lexical-structure.md` §2.7, `20-appendix-grammar-sketch.md`, `21-changelog.md` | the rule |
| `../dazzle-lang.github.io/src/content/docs/` | every tour page that writes `&Trait` |
