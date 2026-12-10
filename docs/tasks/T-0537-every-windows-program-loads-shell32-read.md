---
id: T-0537
title: Every Windows program loads shell32 to read its command line: 2.6 MiB more peak memory
milestone: M15
status: done
kind: bug
area: runtime
---

In the Windows benchmark table every small Dazzle program peaked about 3 MiB above its C++
half (ecs 7.3 against 4.2 MiB, short_threads 7.3 against 4.4, nbody 7.4 against 4.8). A Dazzle
hello world peaked at 6.4 MiB and a C one at 3.8. The difference was not Dazzle's memory: the
runtime split the command line with `CommandLineToArgvW`, for `Process::args` in UTF-8, and
that function is shell32's. Loading shell32 maps a chain of other system libraries into the
process, and their pages count in the peak working set. A C hello world that calls the same
function peaks at 6.4 MiB too. Every program paid it, whether it read its arguments or not.

## Fixed

The runtime splits the UTF-16 command line itself, `dz_split_command_line`, by the rules
`CommandLineToArgvW` uses (the program's name to its closing quote or a space, with no
escapes; then 2n backslashes and a quote are n and a quote that toggles quoting, 2n+1 are n
and a literal quote, three quotes in a row a literal one). Rust's standard library does the
same, for the same reason. Checked against `CommandLineToArgvW` on two million random lines
of quotes, backslashes, spaces, tabs and non-ASCII text: no difference. The program imports
no shell32 with clang, GCC, MSVC or the bundled TCC, so TCC's link no longer names it.

A hello world peaks at 3.8 MiB, as C's does; commit 1.2 to 0.7 MiB.

## Where the code is

| What | Where |
|---|---|
| The splitter and `dz_process_start`, which keeps the arguments | `crates/dz_c/src/runtime.rs`, `dz_split_command_line` |
| TCC's link, which named `-lshell32` | `crates/dz/src/cbuild.rs`, the link's libraries |
| What a program's arguments are, tested whole | `tests/run/` programs that read `Process::args` |
