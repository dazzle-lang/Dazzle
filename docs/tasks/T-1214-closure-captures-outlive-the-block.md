---
id: T-1214
title: A closure's captures are gone in C once the block it was made in ends
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found while fixing the defects of the audit of valid programs, 2026-12-24. A closure is a function and the address of an array of its captures'
addresses, and that array was a C local of the block the closure is written in. `if k { fn(x) { … } } else { fn(x) { … } }`,
a `switch`'s arm, a block's value, an `or`'s and `f = fn(x) { … }` in an inner block each hand the closure out of that
block, which is valid while what it captured lives. GCC gives the storage to something else: an optimised build
crashed or printed another number. Clang and MSVC kept it by chance, and AddressSanitizer did not see it, since a C
compound literal is not poisoned as its scope ends.

Two holes lay beside it. **A closure over a local that is itself a reference** was in what that views and not in the
local, so it could be kept past the local's block and past the function: `return K{ f: fn() { return p.x } }`, for a
`p: &P`, compiled and called through a dead frame, an access violation from GCC's `--release`. And one kept from a
loop's first pass, over the pass's own `let p = …`, gave a later pass's value.

**Done** (2026-12-24). A closure made in an inner block has its array, and the copies of the text and slices it captures,
declared where the function starts, and written where the closure is made. In a loop two values of one closure share
it, and hold the same, since what differs between passes is a local of the pass, which no closure over it outlives
(T-1215). That is true of a captured view now as well: the closure ends with the innermost block one is declared in,
and with the function when each is a parameter, as §7.8 says, "never returned past what it captures".

## Where the code is

| What | Where |
|---|---|
| a closure in C | `crates/dz_c/src/lower/coerce.rs`, `closure` |
| what is declared where the function starts | `crates/dz_c/src/lower.rs`, `Lower::envs` |
| the captures as a place that ends | `crates/dz_flow/src/ties/held.rs`, `captures_view`; `ties/body/places.rs`, `captures_of` |

Tests: `tests/run/closure_outlives_its_block`, whose `--release` build with GCC failed;
`tests/errors/closure_kept_past_a_capture`.
