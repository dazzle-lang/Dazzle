---
id: T-1544
title: dz run fails when an antivirus still has the new program open
milestone: M12
status: done
kind: bug
area: cli
filed: 2026-12-29
---

`dz run` could say `could not run stamped.exe: The process cannot access the file because it is being used by another process. (os error 32)` of the program it had linked a moment before.
Windows does not start a program that another process holds open without sharing it, as what watches the disk may for a moment. Seen once, on 2026-12-29, in the whole suite; the same test passed
three times out of three after it, alone. `dz run` asks again now, every 20 ms for up to five seconds. An access denied is not asked again: it does not pass by itself.

In the same suite `a_panic_ends_the_program_whatever_its_function_does` said "it hung" once more (T-1521), and passed three times of three alone. The program ends itself a second after its log cannot be told, and it
did end, so what took over 30 s was the machine, and what in it is not known. The test takes the soonest of three runs. One that never ends would still stop it.

## Where the code is

| What | Where |
|---|---|
| The run | `run` and `held`, `crates/dz/src/build.rs` |
| The test | `a_program_held_for_a_moment_is_run`, there; `crates/dz/tests/log.rs` |
