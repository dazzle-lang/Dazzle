---
id: T-0615
title: A C string borrowed from a String counts as a value, so C may keep a pointer into it
milestone: none
status: done
kind: bug
area: interop
---

§15.2 says "a function that takes only values is safe to call", and counts a C string as a
value: values "cannot carry a pointer to Dazzle memory for C to keep". §15.1 says the same.
A `&cstr` borrowed from a `String` (§5.3), including one a `String` argument turns into on its
own (§7.2), is exactly a pointer to Dazzle memory. A C function that keeps the pointer then
reads freed memory, and no `unsafe` was written:

```dz
c::sqlite3_bind_text(stmt, 1, format!("{}", name), -1, none)  // SQLITE_STATIC: SQLite keeps it
c::sqlite3_step(stmt)                                          // reads the freed String
```

`stmt` is a handle, and `-1` and the null destructor are values, so the call is safe with no
recipe at all.

**The fix:** a C-string parameter counts as a pointer for `keeps` (§15.1): a library whose
recipe has no `keeps` list makes such a call `unsafe`, and one whose recipe lists the
function makes it `unsafe` too. A `const &cstr`, a literal or `static_text`, lives for the
whole program and stays a value. Language change: a §21 row. Every example's recipe is
checked: one that calls C with text from a `String` and has no `keeps` list gets one, so the
examples build unchanged.

**Decided, 2026-12-13, by the user: the fix as written.** It is the argument that decides,
not the parameter: `InitWindow(1280, 720, "Dazzle")` stays safe with no recipe, and the same
call with text from a `String` needs `unsafe` or a recipe with `keeps`. Rust has no such
hole only because every foreign call there is `unsafe`.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `crates/dz_check/src/lib.rs`, `foreign_unsafe` and `ForeignUnsafe` | whether a C function is unsafe to call; `takes_pointer` is what changes |
| `crates/dz_check/src/lib.rs`, `collect_foreign` | where `takes_pointer` is worked out from the parameters |
| `docs/spec/15-c-interoperability.md`, §15.1 `keeps` and §15.2 | the rule |
| `examples/*/dazzle.toml` | recipes that may need a `keeps` list |
