---
id: D-0215
title: `or` between two optionals, and how a chain reads
status: open
---

**The user decided the first part, 2026-12-24: spec §9.4.** Raised by the game audit of 2026-12-24,
[GAME-12](../audit-game-2026-12-24.md#game-12). Built by T-1033.

**`a or b` where both are a `T?` gives a `T?`**, the first that holds a value, so `a or b or 0` gives a
`T`. It was `DZ0523`, and a second `or` in a row was `DZ0211` whatever stood on its left.

**Open: what follows from it, chosen while building it and not yet the user's.** Each was taken as what
refuses least or is easiest to change:

1. **`or` is left-associative**: `a or b or c` is `(a or b) or c`. The right side of each runs only when
   what is before it held nothing, so both readings run the same things in the same order; read from the
   left, `a or b or return` is `(a or b) or return`, which leaves where neither holds a value.
2. **`DZ0211` stays for a chain that cannot be one**: `n or 0 or 1`, where the first `or` has given a
   value already. The checker reports it, since it needs the types.
3. **A call that can fail still needs a clause of its own**: `load(a) or load(b) or 0` is refused, with
   the help it had, `load(a) or { load(b) or 0 }`. In a chain, the first `Error` would be lost with
   nothing said.
4. **A `!-> T` call on the left does not take a `T?`**: `parse(s) or spare`, `spare: i32?`, is refused,
   as the `Error` would become an absence. Write `parse(s) or { … }`.
5. **A reference and a value give a value**: `m.get(&k) or spare`, with `spare: i32?`, gives an `i32?`,
   as `m.get(&k) or 0` gives an `i32` (D-0189), for plain data only.
