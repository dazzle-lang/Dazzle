---
id: T-0629
title: println!("{x}", …) gives two DZ0526 for one mistake
milestone: none
status: done
kind: bug
area: check
---

`println!("{x}", …)` is two `DZ0526` for one mistake, the count and the name, against
invariant 6. **Settled (2026-12-13, the user):** no interpolation stays (§2.5, §12.9; Rust
has had `{x}` since 1.58, Dazzle chose not to); one error, whose help and certain fix write
`println!("{}", x)`.

**Built (2026-12-13).** A format string with a name in a placeholder is one `DZ0526` for the
whole string, at its first name, the others as secondary labels, and nothing about the count.
The fix writes `{}` (or `{:spec}`) for each name and passes the names among the arguments in
the order of the placeholders: offered when each name is a path of fields and the arguments
given are the other placeholders' or all of them, not for `{x + 1}`. `dz fix` applies it.
`tests/errors/format_names_once.dz` holds the count, `crates/dz/tests/fix.rs`'s
`fix_passes_the_names_a_format_string_wrote` the fix.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, `format_holes` (finds names), `names_in_format` (the one report and its fix) | |
