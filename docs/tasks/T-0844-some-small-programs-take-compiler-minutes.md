---
id: T-0844
title: Some small programs take the compiler minutes or all memory
milestone: M6
status: done
kind: bug
area: generics
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-51](../audit-2026-12-22.md#aud-51): **medium**, helper ran, one case ran. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_mono/src/lib.rs`, about line 40
- `crates/dz_macro/src/lib.rs`, about line 32
- `crates/dz_check/src/check/generics.rs`, about line 64
- `crates/dz_macro/src/matcher.rs`, about line 320

Done 2026-12-23 (r345). Four causes, four limits:

- **Types that double, packs that grow.** `dz_mono` counts the types an instance's arguments are made of,
  not only how deep they nest: past 512 (`MAX_PARTS`) is `DZ0536`, as past 32 deep is.
- **Macros.** The macros one invocation invokes in its expansion write at most 131,072 tokens
  (`MAX_TOKENS`, `DZ0605`; a table written by hand is not counted), and the first limit reached stops the whole expansion: before, every other branch
  was still tried, 2^64 of them.
- **Nested generic calls.** An argument's type, asked for once to infer and once to check at every level, is
  remembered for the scope it was asked in (`arg_quiet`, `call_types`): 18 nested calls take 1.1 s to check in
  a debug build, from 8.1 s, and each level more no longer doubles it.
- **A `syntax` rule that begins with itself**, directly or through another, is `DZ0606` where it is declared.
  The editor matches macros that did not validate, so the matcher has a bound of its own too.

Tests: five programs in `tests/errors`, and `tests/run/nested_calls`, 24 deep. That one needs more than the
2 MiB a test thread has in a debug build, so the two corpus tests of `dz_flow` run on 64 MiB, as `dz` does.
