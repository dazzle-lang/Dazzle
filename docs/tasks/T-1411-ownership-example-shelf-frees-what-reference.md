---
id: T-1411
title: The ownership example's shelf frees what a reference to a book views, and push says no kills
milestone: M22
status: done
kind: bug
area: examples
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `examples/ownership` is a container written by hand, to be learned from. Its `grow` frees the array through C's `free`, and neither it nor `push` says `kills`, so a reference got by `get(0)` is
read after a `push` frees it: heap-use-after-free under AddressSanitizer. It has no `tie`, which is what today's check goes by. It should declare `tie @items = m_data` and `tie [*] = m_data[*]`, and say `kills self@items` on both.

`take` says `in self@*` of memory that C just gave, since something has to be said: there is no way to say that a raw pointer is nobody's yet. The new checker then takes it as the shelf's own, which
the shelf then frees.

## Done

The example is right now. That today's check accepts one written as it was is T-1410.

The shelf declares `tie @items = m_data`, `push`, `grow` and `give_back` say `kills self@items`, and `get` gives `in self@items`: a
book read after a `push` is `DZ0413`. `take` became `room(cap)`, which takes no shelf. A raw pointer from a function with no input may own
what it points at, so it needs no `in` (§6.7). The text of the example said `dz cpp`, and that `let backup = fiction` copies: both were out of date.

Four more clauses that the new checker found less exact than their bodies, none of them a hole:

- `Iterable::map`, `Iterable::filter` and `Text::split` say `in (self@*, ...)`, where what they give points.
- `Owner::from` of `tests/workspace/typed` says `kills other` (T-1409).
- `TreeMap::add` of `bench/generics` says `kills self@values`, a tie to what its entries own. Its caller was told already.
- `alloc` of the three arenas hands on what `alloc_slow` or `alloc_locked` gives inside `unsafe`, as its other path does. The optimised
  machine code of `bench/json`, `std` included, is the same but for one line number in a message, so nothing was timed.
