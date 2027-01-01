---
id: T-1650
title: A killed build leaves its C compiler running, which writes under the next build
milestone: none
status: done
kind: bug
area: cli
filed: 2027-01-01
---

When `dz` is ended from outside, by a task manager, an editor or a tool that gives up waiting, the C compiler or linker it had started goes on, and
writes its object or the program when it is done. The next `dz build` does not know of it: `building.lock` goes with the `dz` that held it. Ctrl+C in a
terminal reaches every process there, so that is not this.

Seen twice on 2027-01-01, on Windows, by the C backend with gcc, and both files show it, each written after the stamp that says it was done:

- `a_build_stopped_half_way_is_finished_by_the_next` (`stamp.rs`) failed in the full suite: the program `dz run` had just linked stopped with an access violation. Its
  `stamped.exe` was written again 0.7 s after the build's stamp. Started again it was right.
- 1 of 384 builds killed at a random moment: "the linker could not find something the program calls", its `stamped.o` written 0.3 s after the stamp of the
  compile. `dz run` once more gave the right program.

So what is left is a build that fails or a program that stops, once, and the next `dz run` mends it. 0.7's work did not bring it: with a compiler that waits four
seconds before it writes, a `dz` killed meanwhile, and a build after, the program and the object are written over by the killed build's compiler with the `dz` of ab69fb5f2 as with today's.

**Mended** by waiting for it, in place of ending it. A build's compilers, and all they start, inherit a file that `dz` holds locked, `building.tools0` beside `building.lock`, so the
system says when the last of them has ended, however `dz` did. `building.lock` names that file while a build runs and is emptied when it ends. A build that finds a name there waits, and
says so after 0.3 s. It is one rule for the three systems and for a CMake library's tree, whose lock is the same. It waits ten minutes at most.

Of the two ways thought of first, a job object ends the compilers only on Windows: Linux ends a child and not what the child started, and macOS neither. Output under another name
leaves out CMake's trees, and MSVC's linker, which changes the last program in place. MSVC's `mspdbsrv`, which stays after `cl /Zi`, does not keep the file (tried).

Held by `a_build_waits_for_the_compiler_a_killed_one_left` (`stamp.rs`), which fails without it. Run on Windows with gcc, clang and cl. On Linux only the rule itself was tried, by a script: a file
locked by `flock` and inherited stays locked until the child of a killed process ends. Linux and macOS run the test in CI.

| What | Where |
|---|---|
| the lock a build holds, and what its compilers do | `crates/dz/src/native.rs`: `TreeLock`, `inherited` |
