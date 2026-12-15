---
id: T-0664
title: "std's doc comments document parameters and results with @param and @return"
milestone: M9
status: done
kind: feature
area: stdlib
---

D-0171 (2026-12-15, the user's preference) makes Doxygen's `@param name …` and `@return …`
the way a doc comment documents a function's parameters and result. `std`'s 2,027 doc lines
were written before it, in prose that names parameters in backticks:

```dz
/// Put `s` in at byte `at`, which must be where a character starts or the end.
pub fn insert_str_at(&mut self, at: usize, s: &str, loc: SourceLocation = #location) kills self@text {
```

becomes

```dz
/// Put a string in at a byte offset.
/// @param at the byte to put it at: where a character starts, or the end
/// @param s the text to put in
pub fn insert_str_at(&mut self, at: usize, s: &str, loc: SourceLocation = #location) kills self@text {
```

**What to do.** Each `pub` function, method and constructor in `crates/dz_project/src/std/`
whose comment says what a parameter is or what it returns: move that into `@param` and
`@return` lines, keeping the first sentence as the summary. Leave out a parameter defaulted
to `#location`, as the editor's stub does, and leave alone a comment that says nothing about
its parameters (`/// The length in bytes.` on `byte_len` has no `@return` to add: the summary
is what it returns). A comment's other text (why, what it costs, what it ties) stays prose
under the commands' lines, or above them.

Go one folder of `std` at a time (`collections/`, `text/`, `memory/`, …), one commit for the
whole task. Doc comments are not in any snapshot of the checker's, so `cargo test -p
dz_check` shows nothing moved; `dz_lsp`'s hover tests quote a few `std` comments
(`crates/dz_lsp/tests/ide.rs`), which then change. Check the rendering on a few with hover
in the editor, or `ide::doxygen` in a test.

## Where the code is

| What | Where |
|---|---|
| The standard library | `crates/dz_project/src/std/**/*.dz` |
| The comments rewritten most | `collections/list.dz`, `collections/hash_map.dz`, `memory/scope_pool.dz`, `text/text.dz`, `text/string.dz` and `string_32.dz` (kept identical), `math/mat4.dz` |
| How the editor lays a comment out | `crates/dz_lsp/src/ide.rs`: `doxygen`, `doc_parts` |
| The test that compiles the examples in `std`'s comments | `crates/dz/tests/doc_examples.rs` |
| The convention | `docs/decisions/D-0171-*.md`, spec §2.3 |

## Done (2026-12-15)

About 200 comments in 49 files now carry 246 `@param` lines and 74 `@return` lines; only
`///` lines changed. How the rules were read, so a comment written later matches:

- **The summary names no parameter.** "Add `v`" is "Add an element." with `@param v the
  element`; "Put `s` in at byte `at`" is "Put a string in at a byte offset." Prose that says
  why or how may still name one in backticks.
- **The commands come last**, after the prose and any ```` ```dz ```` example, since a line
  after a command is read as its continuation. A command's text starts lower case and has no
  full stop; a long one continues on the next line with no extra indent.
- **`@return` holds what the summary does not**: the `none` case (`@return the element, or
  `none` when the list is empty`), a `bool`'s meaning, which index. "The length in bytes."
  has none. A method with no parameters may still have one, for its `none` case (`pop`,
  `parse_i64`).
- **Once a comment has a `@param`, every parameter has one** where the code makes what it is
  certain: `perspective`'s `fov_y`, `aspect`, `near` and `far`, `resize_in_place`'s `align`.
  A `#location` parameter never has one, nor `self`.
- **`pub(module)` counts**: `scope_pool.dz`, `tracker.dz`, `HashMap::find_by` and
  `write_number` are documented the same way, since `std`'s own code reads them on hover.
- **An empty `(&T)?` is `none`**, as spec §5 says (`null` for one is `DZ0501`): fifteen
  comments of `List`, `HashMap`, `Deque`, `BinaryHeap`, `SlotMap`, `TypeMap`, `StrKeys` and
  `Text` said `null`, and their `@return` lines say `none`. `null` stays where a C pointer is
  returned (`scope_pool.dz`).
