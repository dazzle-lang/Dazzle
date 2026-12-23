---
id: T-0971
title: `dz bind` drafts modules that do not parse or check
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-23
---

From the audit of 2026-12-23, B15: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

Header names that are Dazzle keywords, and a C++ `using Fn = int(*)(int)`.

**Done** (2026-12-23). What a header calls by a word Dazzle keeps, a function `match` or a struct
`impl`, cannot be written in Dazzle, by any path (§2.7), so `dz bind` leaves it out of the draft with
what takes or returns it, and a comment in the draft lists them all. They were written as they are, and
the draft did not parse, so nothing in it could be checked. A struct with a field so called, `in`, stays the
library's where it was copied, since the copy named it to convert it.

And a callback type in a C++ namespace, `n::Inner`, is named by its path, which is what the draft
exports; it was named `Inner`, which is nothing's.

Whether Dazzle should have a way to write such a name, so that a program can call the library's
`match`, is the user's to say: today it needs a C function of another name.

## Where the code is

| What | Where |
|---|---|
| what can be written | `crates/dz/src/bind.rs`, `writable`, `unwritable`; what is left out, `generate` |
| tests | `crates/dz/tests/run.rs`, `a_binding_leaves_out_what_dazzle_cannot_name` |
