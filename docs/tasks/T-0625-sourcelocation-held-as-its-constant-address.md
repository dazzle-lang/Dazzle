---
id: T-0625
title: A SourceLocation is held as its constant's address in the C, so passing one on costs nothing
milestone: none
status: done
kind: bug
area: codegen
---

The recorded benchmark run of 2026-12-13 found `ecs` 61% slower with g++ than on 2026-12-10
(92 to 148 ms, 36% more instructions), and `ecs_frames` 19%; clang's were unchanged. A
bisection over the 105 commits between named T-0576, which gave `index` and `index_mut` a
`loc: SourceLocation = #location` to panic at. A `SourceLocation` was a 24-byte struct passed
by value: `List::index`, inlined into the hot loop, passes its `loc` on to the panic it may
make, and g++ wrote the struct into the call's outgoing-argument area on every pass of the
loop, though the call is never taken. On `x86-64` a struct of more than 16 bytes goes on the
stack, and on Windows one of more than 8 is copied for the call and passed by address. In a
reduction (an inlined `index` called twice in a loop), g++ ran 65 instructions where it ran
45 with the location passed by pointer. Spec §12.7 says a location "costs nothing at run time".

The fix: every `SourceLocation` is made by `#location`, a constant of the program
(`static const dz_SourceLocation dz_l_…`), so the C holds one as that constant's address,
`dz_loc`, one register wide. A `&SourceLocation`, `Error.location`, is a pointer to one, as
a reference to any value is; the four slots `error(...)` keeps hold `dz_loc`s.

The constant is `const`, so a location's fields cannot be written. They could before: `let
mut l = #location; l.line = 5` was valid and wrote the copy. It is now DZ0507, "cannot assign
to a field of a `SourceLocation`", as Rust's `Location` is a `&'static` read through getters.
That is a language change, the user's call (2026-12-13): a location is not changed once made. Nothing in the corpus wrote one.

## Measured (2026-12-13, Linux)

`tools/bench_ab.py --instructions`, HEAD (be96e8a7, with the regression) against the fix, 7 runs a side. Every program's peak memory and page faults are unchanged.

| program | g++ instructions | g++ time | clang instructions | clang time |
|---|---:|---:|---:|---:|
| `ecs` | 0.738x | 0.609x | 1.000x | 0.976x |
| `ecs_frames` (six ways) | 0.84 to 0.85x | 0.84 to 0.87x | 0.993 to 1.000x | 0.97 to 1.01x |
| `generics` | 0.888x | 0.930x | 1.000x | 0.999x |
| `astar` | 0.957x | 0.954x | 0.999x | 0.998x |
| `parse_then_build` | 0.956x | 0.935x | 0.982x | 0.985x |
| `json` | 0.961x | 0.975x | 0.996x | 0.972x |
| `frame` | 0.975x | 0.979x | 0.976x | 0.990x |
| `double_buffer` | 0.984x | 0.991x | 0.980x | 1.008x |
| `words` | **1.018x** | 0.987x | **1.010x** | 1.027x |
| `load_once` | **1.022x** | 0.980x | 1.000x | 1.015x |
| the rest | within 0.5% | within noise | within 0.5% | within noise |

`ecs` with g++ is back where it was on 2026-12-10 (2,751 million instructions; it was 2,750.7 before T-0576).

Two rows are worse in instructions, and neither is a location's cost: neither hot loop touches one. Callgrind's per-instruction counts show g++ allocating registers differently once the function's cold paths changed shape (a panic's argument was a 24-byte struct on the stack, and is now one `lea`):

- `words` (g++): `main`'s byte loop reloads the text's pointer and end from the stack each pass, 2 loads on 13.6 million passes, and a branch of the inner loop gained 3 instructions on 11.6 million; another lost 3 on 11.4 million. Its time is 1.3% better with g++; with clang it runs 1.0% more instructions in `main` for the same reason.
- `load_once` (g++): one 64-bit constant of SplitMix64 is loaded with `movabs` on each of 16 million passes instead of kept in a register, 1 instruction in 39. Its time is 2% better.

Not measured on Windows, where a struct over 8 bytes is copied for every call, so a location's copy cost more there than here.

The two rows worse in instructions, `words` and `load_once`, were accepted by the user as exceptions (2026-12-13): register allocation in g++, not a location's cost, and both run faster.
