---
id: T-0454
title: A str has no is_empty, and DZ0505 calls the missing method a field
milestone: M12
status: done
kind: feature
area: stdlib
---

Met in the roguelike's console (T-0138, 2026-12-07), six times in one file: an argument
trimmed and asked whether anything is left,

```dz
fn heal(w: &mut World, args: &str) !-> String {
    let text = args.trim()
    if text.is_empty() { … }
```

is refused:

```
error[DZ0505]: `&str` has no field `is_empty`
   │     if text.is_empty() {
   │             ^^^^^^^^ not a struct
```

Two things, both small:

1. **`is_empty` is a method of `String` and not of `str`.** `Text`, the trait both
   implement (`std/text/text.dz`), has `len` and every search, but not `is_empty`, so
   `name.trim().is_empty()`, the commonest question asked of a piece of text, cannot be
   written; the console writes `text.len() == 0`. Adding it to `Text` beside `len` is the
   obvious fix, but `String` has its own `is_empty` (on `byte_len`), so either it moves to
   `Text` or the two must not clash: check how a method of a type and one of a trait it
   implements, of the same name, resolve (§7.6) before choosing. It is a change to `std`, so
   the whole suite runs on it (CLAUDE.md, Conventions).
2. **The message calls a method call a field.** For a number the checker says "has no field
   or method" and lists its methods (T-0308, row 7); for `&str`, a slice (`&[]bool` met it in
   "Steering by maps", T-0138) and every other type that is not a struct it still says "has
   no field `is_empty`" labelled "not a struct", where the code called a method. It should
   say "no method", name the type's methods as the number's case does (`dz api Text`), and
   offer the closest (`len`).

## Where the code is

| What | Where |
|---|---|
| `Text`, what a `str` and a `String` both read with | `crates/dz_project/src/std/text/text.dz` |
| `String::is_empty` | `crates/dz_project/src/std/text/string.dz` |
| The "has no field … not a struct" fallback, after the number and optional cases | `crates/dz_check/src/check.rs`, the field access that reports `NO_SUCH_FIELD` (search `"not a struct"`) |

**Done 2026-12-10 (r246).** `Text::is_empty`, and DZ0505 says "has no method" with the nearest when the name is called.
