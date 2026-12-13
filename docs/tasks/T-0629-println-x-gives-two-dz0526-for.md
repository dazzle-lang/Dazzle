---
id: T-0629
title: println!("{x}", …) gives two DZ0526 for one mistake
milestone: none
status: open
kind: bug
area: check
---

`println!("{x}", …)` is two `DZ0526` for one mistake, the count and the name, against
invariant 6. **Settled (2026-12-13, the user):** no interpolation stays (§2.5, §12.9; Rust
has had `{x}` since 1.58, Dazzle chose not to); one error, whose help and certain fix write
`println!("{}", x)`.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, `check_format_args`, `format_macro` | the two reports |
