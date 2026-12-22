---
id: T-0775
title: A check spends a quarter of its time in Windows' allocator, and the ties check asks the same things over
milestone: none
status: done
kind: feature
area: tooling
---

The user asked, 2026-12-22, whether compiling could be faster by how lists and memory are
allocated in lexing and parsing. Measured on `examples/roguelike` (10,213 lines), Windows 10,
`dz check`: lexing and parsing are 60 ms of 1.55 s, so what they allocate is not where the time
goes. Ownership was 1.0 s of it, and a sampling profile said why: the same types and signatures
cloned and dropped over and over.

## Done (2026-12-22)

- **`dz` allocates with mimalloc**, in every build but the web's: a quarter off a check on
  Windows, the C it writes unchanged. Not measured on Linux or macOS, whose allocators are
  faster than Windows'.
- **`TypeTable::abstract_method`** compared every method name of a type with every other to
  find a virtual one with no body, at each path the ties check resolved: 11% of ownership. It
  first asks whether there is one.
- **A call's signature is worked out once a walk** (`Analysis::signature`), not at each of the
  five places that ask and on every pass over the loops around it, and its clauses' canonical
  paths once (`ties::Known`): 30% of ownership was `normalize`.
- `tie_decls` lends the declarations instead of cloning them, a type's name is written only for
  an error, and the signatures' map hashes a symbol by a multiplication.

`examples/roguelike`, medians of 7 checks and the best of 3 one-line edits, before and after:

| Phase (`--timings`) | Check, ms | Edit's build, ms |
|---|---|---|
| lex and parse | 60, 48 | 62, 46 |
| type check | 283, 176 | 274, 168 |
| placement | | 502, 196 |
| ownership | 1,051, 385 | 918, 363 |
| instantiate generics | 82, 54 | 110, 89 |
| emit C | | 633, 428 |
| C compiler (GCC) | | 3,648, 3,695 |
| total | 1,550, 838 | 7,001, 5,734 |

The C written for the 223 programs of `tests/run` and `tests/workspace`, and the diagnostics of
the 442 files of `tests/errors`, are byte for byte what they were.

What is left of ownership is flat: no one function has 10% of it. It walks each body twice,
once for ties and once for homes (`analyse_body_writing`, `analyse_homes`), and placement a
third time; one walk for all three would be the next large saving, and is a change of design.

**The C compiler is most of an edit's build**, and which one it is matters more than all of the
above: `rogue.inst.c` (42,000 lines) takes GCC 3.45 s, clang 1.54 s and TCC 0.07 s, unoptimised.
A release carries TCC and a debug build uses it; a `dz` built from source has none beside it, and
takes `cc`.

## Where the code is

| What | Where |
|---|---|
| The allocator | `crates/dz/src/main.rs`, `ALLOC` |
| A call's signature, once a walk | `crates/dz_flow/src/ties/body.rs`, `Analysis::signature` |
| A signature's canonical paths | `crates/dz_flow/src/ties.rs`, `Known` |
| Where TCC is looked for | `crates/dz/src/toolchain.rs`, `bundled_tcc` |
