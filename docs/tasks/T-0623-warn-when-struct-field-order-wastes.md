---
id: T-0623
title: Warn when a struct's field order wastes padding, with a fix that reorders it
milestone: none
status: open
kind: feature
area: tooling
---

The user's call (T-0602, 2026-12-12): Dazzle keeps C's layout and never reorders a struct's
fields (§7.3, D-0085), so a struct written carelessly carries padding, `a: u8, b: u64, c: u8`
24 bytes where 16 would do. D-0085 already names a warning as the help, and as tooling, not
a rule. Build it:

- **When.** A struct whose size on the target would shrink if its fields were ordered by
  alignment, largest first, by at least one alignment unit of the struct. Not a struct with
  a base or a derived type, whose layout starts with the base's; not one imported from C or
  C++, whose layout is the header's; not a `view` struct only held in locals, if that turns
  out noisy (check against the examples first).
- **What it says.** A warning, one per struct, at its name: the size now and the size
  reordered, "`Packet` is 24 bytes and could be 16", with the order as the help. The hidden
  fields of §7.3 count, where they are.
- **The fix.** The fields in the smaller order, which `dz fix` applies. Certain only when
  nothing depends on the order: no struct literal of the type gives its fields by position
  (`Vec3{1, 1, 1}`), which reordering would change the meaning of, and no C code mirrors it.
  Otherwise offered, not certain.
- **Noise.** Run it over `std` and every example first; a warning that fires on most of
  them needs a narrower rule, or to be off by default (a `dz check --pedantic`), which the
  user then decides.

A code from DZ09xx (checker, continued), a `dz explain` entry with a wrong and a right
program, and a `tests/errors` case. Warnings are made as `Diagnostic::warning` in
`dz_check` (`UNUSED_RESULT`, `WHILE_TRUE`).

| Where | |
|---|---|
| `crates/dz_check/src/check/decls.rs` | where a struct's declaration is checked; `Diagnostic::warning` as `WHILE_TRUE` makes it |
| `crates/dz_c/src/lib.rs`, `arena_fields` | which structs hold the hidden arena pointer |
| `docs/spec/07-declarations.md`, §7.3 Layout | the rule the warning helps with |
