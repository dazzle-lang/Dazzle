---
id: T-0882
title: Things with no test at all
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-11](../audit-2026-12-22.md#test-11), which says what to cover.

**Most of it done by 2026-12-28.** The functions have tests, and so have `--stdout`, `--out`, `exclude` and `lib_dirs`; and the codes these do:
DZ0102, 0208, 0308, 0320, 0322, 0323 and 0579 in `tests/errors/`, DZ0101 in `crates/dz_driver/tests/encoding.rs`. Writing them found that
`max!(1, 2` with nothing to close it was told at the end of the file, or not at its bracket, and that an `impl` for a type that nothing
declares was told twice. DZ0587 is for `std` alone, whose allocators a program cannot name, DZ0804 is a compiler bug's, and
DZ0210 and DZ0803 are no longer given.

**Left:** `--cxx`, which no test names, `link_libs`, which only the test of a bad manifest does, and the installers and the hooks, which nothing runs but a release and a session.

**Closed** (2026-12-28). `the_cxx_flag_names_the_cpp_compiler` and `a_library_built_already_is_linked_by_name` in `crates/dz/tests/library.rs` hold `--cxx`, over `[build] cxx`, and `link_libs` with `lib_dirs`.
The installers have had `crates/dz/tests/install.rs` since T-0822. The hooks are left with no test: they are run by every session, and change no program.
