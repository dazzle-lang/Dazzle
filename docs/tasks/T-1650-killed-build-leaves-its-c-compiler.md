---
id: T-1650
title: A killed build leaves its C compiler running, which writes under the next build
milestone: none
status: open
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

Not looked at: Linux and macOS, where a killed parent leaves its children running too, and the Cranelift backend, whose link by TCC is short.

**What may mend it.** On Windows a job object that ends what is in it with the `dz` that holds it. Everywhere, each compile and link writing to a name of its own, renamed
to the real one by `dz` (as `shared::place` does for the shared objects), so that one left running never writes where another build reads; a linker that changes the last program in place (MSVC's) needs that one to be there, which has to be measured.

| What | Where |
|---|---|
| the program's link | `crates/dz/src/cbuild.rs`, `crates/dz/src/clif.rs`: after `Aside::of` |
| the lock a build holds | `crates/dz/src/native.rs`: `TreeLock::of_build` |
| a file put in place whole | `crates/dz/src/shared.rs`: `place`, `temp_of` |
