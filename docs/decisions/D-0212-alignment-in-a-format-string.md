---
id: D-0212
title: How a format string says which side of a width a value goes
status: decided
---

§12.9 said alignment was not part of the set, so a table with numbers at the left or names at the right
took a `format!` inside a `print!` (GAME-20, T-1011). A width together with decimals, `{:8.2}`, was there
already.

**Settled (2026-12-24, the user): `<`, `^` or `>` before the width**, `{:<8}`, `{:>8.2}`, `{:<6x}`,
as Rust, Python and C++'s `std::format` write it, and as §12.9 itself spelled it when it left it out. "A
width comes first and combines with the rest" still holds, with the side as part of the width.

- **Without one, nothing changes**: numbers at the right, the rest at the left.
- **`^` puts the value in the middle** ("if Rust has it then add it too"), and an odd space goes after
  it, as Rust's does.
- **It needs a width**, so `{:<}` is an error, and **zeros go before a number**, so `{:<08}` and `{:^08}`
  are too. `{:>08}` is `{:08}`.
- **Text, or a type's own `Format`, goes to the right of at most 128 characters.** What pads it goes before
  it, so it has to be kept until it ends, in the formatter's buffer of 512 bytes; keeping more would
  allocate, which `print!` and `panic!` never do. The middle has the same limit, for a number as well. A
  number at the right has no limit, nor has the left.

**Left out: another fill, `{:*<8}`.** Nobody has asked for it. It can be added without changing what is
here.
