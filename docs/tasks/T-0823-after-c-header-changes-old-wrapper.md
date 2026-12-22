---
id: T-0823
title: After a C++ header changes, the old wrapper is used for good
milestone: M7b
status: done
kind: bug
area: interop
---

From the audit of 2026-12-22, [AUD-60](../audit-2026-12-22.md#aud-60): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/wrap.rs`

**Done** (2026-12-22): `run` in `crates/dz/src/wrap.rs` replaces the object it found stale, and
keeps one only where another build put it there meanwhile, told by the time the stale one was
written.

Failed compiles were worse than the audit read. A failure had the object's stamp, so where a header
broke a wrapper that had an object, the build after the failing one linked the object of the header
before. And the headers a failed compile read were not recorded, so once a wrapper failed, mending
the header did not help: `dz` repeated the old error for good. A failure has a stamp and a list of
headers of its own now; clang, GCC and `cl.exe` all write the list though the compile fails.

A cache from before may hold a stale object with a stamp that says it is current, so the folders'
names have a format number, `FORMAT`: each library is wrapped once more after this `dz`.

`crates/dz/tests/headers.rs`, run here with clang, GCC, `cl.exe` and TCC with DLLs.
