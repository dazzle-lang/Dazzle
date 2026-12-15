---
id: D-0171
title: How a doc comment documents a function's parameters and result
status: decided
---

**Decided by the user, 2026-12-15 (T-0072), r281: spec §2.3.**

**The question.** A doc comment (`///`) is free text. T-0072 asked for the editor to write a
stub when `///` is typed above a function, with a line per parameter, which needs a
convention for what such a line looks like. `std` writes prose, naming parameters in
backticks: "Put `s` in at byte `at`, which must be where a character starts or the end." A
C or C++ header that `import cpp` reads writes Doxygen, which hover already laid out.

**The rule.** A doc comment documents a parameter with Doxygen's `@param name what it is`,
and what a function gives back with `@return what it is`, one command to a line, each
continued on the lines after it until a blank line or the next command:

```dz
/// Put a string in at a byte offset.
/// @param at the byte to put it at: where a character starts, or the end
/// @param s the text to put in
pub fn insert_str_at(&mut self, at: usize, s: &str, loc: SourceLocation = #location) kills self@text {
```

Doxygen's other commands that carry meaning are read too (`@brief`, `@note`, `@warning`,
`@see`, `@code` … `@endcode`, `@p name`), each also spelled with `\`, as Doxygen accepts; a
command it does not know is kept as text. The editor lays them out on hover, and shows a
parameter's `@param` in signature help while that argument is typed. Typing `///` above a
function, method or constructor offers a stub with one `@param` per parameter and an
`@return` when it returns something.

**Why Doxygen, the user's preference.** It is what C and C++ libraries a Dazzle program uses
already write, so the editor reads one convention whichever side a declaration is on, and it
gives each parameter a line a tool can find by name.

**What stays free.** Prose is still a doc comment, and a comment with no command is shown as
written. Nothing checks a comment: a `@param` naming no parameter is not an error. A
parameter defaulted to `#location` is filled in by the compiler at every call, so the stub
leaves it out. `std`'s comments are prose, written before this; T-0664 rewrites them.
