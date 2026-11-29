---
id: T-0302
title: DZ0527 names &mut {unknown} for an argument whose type was already refused
milestone: M20
status: done
done: 2026-11-29
kind: bug
area: checker
---

Found 2026-11-29, writing a first program in a review of the project.

**What it is.** A value whose type the checker has already refused is reported a second
time when it is written into an error's message, and the second report shows the checker's
own placeholder:

```dz
fn f() !-> i32 {
    let mut parts = List<&str>()          // DZ0517: a view as a type argument, which is right
    parts.push("a")
    return error("bad {}", parts[0])      // DZ0527: `&mut {unknown}` cannot be written into an `Error`
}
```

The first error is the mistake. The second is not one: `parts[0]` has no type only because
`parts` was refused, and `{unknown}` is no type a user can write or look up.

**Why it matters.** It is one mistake said twice, which the checker avoids everywhere else
(invariant 6's rule, kept past the parser), and the second message sends a reader looking
for what is wrong with their `error(…)` call. In the program that found it, one `List<&str>`
gave three of these.

**Why it is this way.** The argument check skips a value already reported with
`t.is_wildcard()`, which is true of an unknown type and false of a reference to one: indexing
a refused `List` gives `&mut {unknown}`.

**What it would take.** Compiler work only, no language change. Either the skip sees through
a reference, a pointer and an optional, or indexing a value of unknown type gives the unknown
type itself; the second fixes every other check that reads the result too, and is the one to
try first. A `tests/errors` file with the program above, expecting `DZ0517` alone.

## Where the code is

| Piece | Location |
|---|---|
| The skip that misses it | the `t.is_wildcard()` test before `NOT_FORMATTABLE` in `crates/dz_check/src/check.rs` (~8284, and the three other `NOT_FORMATTABLE` sites) |
| What an index of an unknown type gives | the `Index` arm of `expr` in `crates/dz_check/src/check.rs` |

**Done 2026-11-29.** The two checks of what is written into an error or a format skip an argument whose type, behind any reference or pointer, was already refused (`t.peeled().is_wildcard()`). `tests/errors/refused_type_reported_once_in_error.dz` expects `DZ0517` alone. Indexing a value of unknown type still gives a reference to it; nothing else was found reporting through one.
