---
id: D-0176
title: "unsafe code may view C memory kept for good as a const &[]T"
status: decided
---

Raised reviewing raygui's `GuiGetIcons` (2026-12-15). raygui's icon table is never freed and
never written: loading icons allocates a new table and leaves the old one as it was. The
user wants `gui::icons() -> const &[][8]u32`, a view with no copy. A `const &` is static
storage nothing ever kills (§5.3), which this memory is, but Dazzle has no way to make one
from a pointer, and a reference result tied to nothing is `DZ0571`.

**Proposed by Claude:** a `std` function only `unsafe` code may call,
`static_slice(p, len) -> const &[]T`, whose caller promises the memory is never freed nor
written for the rest of the program. It panics on a null `p`. The user agreed (2026-12-15).

Weighed and not taken: a cast, `unsafe { p as const &[512][8]u32 }`, since `as` converts
numbers and pointers and would hide a promise about memory, and cannot take a length known
only at run time; a recipe key, `forever = ["GuiGetIcons"]`, since C does not say the length
and the promise would sit in the manifest, away from the code it vouches for; and a scoped
call, `with_icons(|icons| …)`, which is safe today but costs every caller a closure.
