---
id: T-1240
title: The Cranelift backend made functions Cranelift's verifier refuses
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

Twelve of `tests/run`'s programs, `or_return` and `switching` among them, were refused by `--backend cranelift` with "invalid block
reference" in a debug build of `dz`, and built by a release one: the verifier was on under `debug_assertions` alone.

The verifier was right. Where an `if` whose branches both return is the last statement of a function, what is dead in each branch
still jumps to the block after it, and nothing was ever put in that block, since nothing reaches it. A block with no instruction is
not in the function. A release build removed the dead jumps after the verifier would have run, so its machine code was right: the
582 objects of the programs it builds, debug and `--release`, are the same bytes before and after the fix.

## Where the code is

| What | Where |
|---|---|
| the end of a function | `crates/dz_clif/src/lower.rs`, `function` |
| whether the verifier runs | `crates/dz_clif/src/emit.rs`, `target`; `DZ_CLIF_FLAGS` overrides it |

**Done.** The last block always ends, in a trap where nothing reaches it. `crates/dz/tests/cranelift.rs` turns the verifier on in
every build of `dz`; a release `dz` still leaves it out, for speed.
