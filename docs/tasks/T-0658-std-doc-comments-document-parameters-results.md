---
id: T-0658
title: "std's doc comments document parameters and results with @param and @return"
milestone: M9
status: open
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

| What | Where |
|---|---|
| The standard library | `crates/dz_project/src/std/**/*.dz` |
| How the editor lays a comment out | `crates/dz_lsp/src/ide.rs`: `doxygen` |
| The convention | `docs/decisions/D-0171-*.md`, spec §2.3 |
