---
id: T-0719
title: A shared object placed while the virus scanner holds it fails the build
milestone: M12
status: done
kind: bug
area: build
---

Seen 2026-12-16 on Windows: the first `DZ_CC=cl cargo test -p dz --test run -- console files`
of the day failed three tests with `error: cannot write …\dazzle\c\std-…\dz_rt.obj` (and
`std.obj`, `std.inst.obj`): the compiles succeeded, and the object was never put at its name.
Single-threaded it passed, and fourteen runs after, each on cache keys never seen before,
did not fail again, so the cause is not proved.

The shared C objects (T-0350) are compiled to a temporary name and put at their own by a
hard link, else a rename, each tried once (`cbuild.rs`). Both fail while another process
has the new file open without letting it be renamed or linked, which is what T-0507 found
for the C++ wrappers' objects under the test suite's load: the virus scanner opens each new
file, longest for content it has not seen. `shared::rename` already tries again for two
seconds on those refusals; the hard link did not.

Fixed by `shared::place`: the hard link is tried again while Windows refuses it
(`ERROR_ACCESS_DENIED`, `ERROR_SHARING_VIOLATION`, `ERROR_LOCK_VIOLATION`), then falls to the
patient rename, and an object another build put there first is still kept, never replaced.
The error now names the OS error too, so a failure that comes back says what refused.

## Where the code is

| What | Where |
|---|---|
| Placing a shared object | `crates/dz/src/shared.rs` (`place`, beside `rename`) |
| Its caller | `crates/dz/src/cbuild.rs` (`Done::Shared`) |
