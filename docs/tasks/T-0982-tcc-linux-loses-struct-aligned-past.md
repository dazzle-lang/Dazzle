---
id: T-0982
title: TCC on Linux loses a struct aligned past 16 bytes passed by value
milestone: M22
status: done
kind: bug
area: build
filed: 2026-12-23
---

Found by CI, 2026-12-23: `tests/run/parallel_over_aligned`, new with T-0833, printed `47652 wrong` with the
bundled TCC on Linux. `xs.push(w)` of a 32-byte aligned C struct stored zeros.

On x86-64 Linux such a struct goes on the stack. TCC's functions look for it at an offset rounded up to its own
alignment (32 or 64), and TCC's callers align the stack to 16 and no further, so the function read beside it.
Windows passes a pointer, and arm64 rounds the same on both sides.

Done 2026-12-23: the bundled TCC is built with one more change, `tcc_stack_args` in `tools/release.py`, which
rounds to 16 at the most on both sides. A struct TCC passes by value to a function another compiler
built, or gets from one, may still be looked for elsewhere where it is aligned past 16: the C ABI aligns
the caller's stack further, which TCC cannot. That is the same limit as T-0967's.

`parallel_over_aligned`'s `wide32` and `wide64` are the test; CI's Linux row runs it with this TCC.

## Where the code is

| What | Where |
|---|---|
| The change to TCC, and its licence note | `tools/release.py`: `tcc_stack_args`, `cmd_tcc` |
| The TCC it changes | `x86_64-gen.c`: `classify_x86_64_arg`, `gfunc_call`, `gfunc_prolog` |
