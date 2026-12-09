---
id: T-0497
title: The runtime declares DiscardVirtualMemory where MinGW's and TCC's headers do not
milestone: none
status: done
kind: bug
area: runtime
---

`dz_native_pages_discard` on Windows calls `DiscardVirtualMemory` (T-0476's holes giving
their pages back). That call is Windows 8.1's (`_WIN32_WINNT` 0x0603). MinGW-w64's
`memoryapi.h` declares it only for a `_WIN32_WINNT` that new, and MinGW defaults to Windows
7's 0x601, so gcc warned `implicit declaration of function 'DiscardVirtualMemory'` in every
program's `dz_rt.c` (CLAUDE.md invariant 7). TCC's headers, which are Windows Server 2003's,
do not declare it at all. MSVC's SDK declares it, and CI's Windows rows did not build with
MinGW, so it was found locally (2026-12-09, gcc 13.1 from MSYS2). It failed `matrix`'s
`every_construct_runs_wherever_it_is_written` and, in `run.rs`,
`a_function_that_never_returns_is_noreturn`, `the_generated_code_builds_clean_under_wall_wextra`,
`every_program_produces_its_expected_output` and `regions_change_nothing`.

Done: the runtime declares it where those headers do not, beside the other declarations it
makes for TCC. The import libraries already have it: MinGW's `libkernel32.a`, and the
bundled TCC's `kernel32.def`, which `tools/release.py tcc` writes from Windows 10's
`kernel32.dll`. A `_WIN32_WINNT` of 0x0603 or later takes MinGW's own declaration. Defining
`_WIN32_WINNT` in the runtime instead would also have changed every other declaration from
`windows.h`, and clashed with a `-D_WIN32_WINNT` from the user's flags.

## Where the code is

| What | Where |
|---|---|
| The declaration | `crates/dz_c/src/runtime.rs`, after the `__TINYC__` block of Windows declarations |
| The call | `crates/dz_c/src/runtime.rs` (`dz_native_pages_discard`, Windows half) |
| The tests that hold the runtime warning-clean | `crates/dz/tests/run.rs` (`the_generated_code_builds_clean_under_wall_wextra`), `crates/dz/tests/matrix.rs` |
