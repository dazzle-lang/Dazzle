---
id: D-0240
title: Whether a view struct may hold a raw pointer that nothing ties
status: open
---

**Open: the owner has not decided it.** Raised by [T-1137](../tasks/T-1137-view-struct-whose-only-view-tied.md),
from looking again at what T-1124 had advised.

A raw pointer in a field says nothing of what it points into. In a view struct with no `tie` naming it,
nothing checks how long the struct is kept, although `view struct` looks as if something did:

```dz
view struct Commands {
    raw: ^mut CommandList          // no `tie @list = raw`
}

let mut c = e.frame()
{
    let mut d = Device::new()
    c = d.frame()                  // accepted
}
c.draw(3)                          // writes to `d`, which is gone: AddressSanitizer says so
```

Making one takes no `unsafe`, since a `&mut` becomes a raw pointer freely (§5.2). Only the method that
reads through it does. So the promise is that method's author's, who cannot keep it: how long the struct
lives is its caller's to decide. The same field in a plain struct is the same hole, and there a reader has
no reason to think it is checked.

What could be done:

1. **Nothing.** `unsafe` is where the promise is made, and §15.2 says to write a `tie`. What there is today.
2. **A warning** on a view struct with a raw pointer field that no `tie` names, which says to write one.
3. **An error** for the same. Nothing in this repository has one now; the bindings in repositories
   of their own were not looked at.
4. **An error only where a safe function gives one out**, with no `in`: `DZ0439`'s rule, asked of a raw
   pointer in a view struct. A binding's private ones are left alone.

**Taken for now: the first**, and the documentation and the example of T-1124 write the `tie`. The
recommendation is the second: it costs a line where it is wrong, and the mistake is one that nothing
else tells an author of.
