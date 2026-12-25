---
id: T-1166
title: "With the shipped TCC, a changed C header is not seen under a folder with a letter outside ASCII"
milestone: M9
status: done
kind: bug
area: tools
filed: 2026-12-24
---

Under `C:/Users/José/…`, `dz run` after a change to a C library's header printed what the old one said: TCC, which a debug build uses,
names its inputs in the system's code page, `read_to_string` refused that as no UTF-8, and `write_stamp_of` took it for "no inputs but the
source". Found by the tools audit (WT-21).

## Where the code is

| What | Where |
|---|---|
| what an object was made from | `write_stamp_of`, `stamp_lines` in `crates/dz/src/native.rs` |
| the depfile, and the code page | `listed` and `in_code_page` there |
| the same for a C++ library's wrappers | `crates/dz/src/wrap.rs`, which calls both |

**Done** (2026-12-25). A depfile that is not UTF-8 is read in the system's code page. One that cannot be read, that is not there, or that names a
file that cannot be read leaves no stamp, so the object is made again. An assembly source is the exception: its compiler writes no
depfile, having no `#include`.

Tests: `an_edited_c_header_builds_again_under_any_name` in `crates/dz/tests/stamp.rs`, `a_depfile_that_cannot_be_followed_leaves_no_stamp` in
`crates/dz/src/native.rs`.
