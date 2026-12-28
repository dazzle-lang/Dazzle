---
id: T-0880
title: Builds notice what changed
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-09](../audit-2026-12-22.md#test-09), which says what to cover.

Related: T-0823 (AUD-60).

**2026-12-28.** With tests by now: an edited C header and C++ header (`crates/dz/tests/headers.rs`, `stamp.rs`), and a compiler upgraded in
place and two builds at once (`stamp.rs`). A build stopped half way was tried by hand on Windows, not made a test: 64 builds of three projects,
one with a C++ library and one with CMake, each after an edit; 36 were killed at a random moment, and the next build gave the new program each time.

**Closed.** Two more in `stamp.rs`: `a_build_stopped_half_way_is_finished_by_the_next` edits a program and its C library, stops the build after each of eight
parts of the time that a whole one takes, and asks that the next gives the new program; `a_changed_lockfile_builds_again` puts another commit in
`dazzle.lock`, as a pull does, and asks for that commit's code. Both passed as written: nothing had to be mended.
