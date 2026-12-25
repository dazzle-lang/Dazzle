---
id: T-1284
title: A build stopped where the program it replaces was open
milestone: M12
status: done
kind: bug
area: cli
filed: 2026-12-25
---

`reuse::an_edit_keeps_the_modules_it_cannot_affect` failed once, on Windows, under a loaded machine: `tcc: error: could not
write '.\build\c\bin\app.exe': Permission denied`. The test runs the program, edits it and builds again at once.

Windows lets nothing write over a program that is running, nor over a file that another process has open without letting
others write. **What had it open that time is not known.** The program itself had ended, since `dz run` waits for it, and
of 960 programs that were started, waited for and written over at once, on 16 threads, none was refused; nor were 144 builds
of 12 projects at a time. What is left is something that watches the disk, a virus scanner or the search indexer, as in
T-0507. A user meets the same, and always where the program is still running, which a game is while it is worked on.

**Done** (2026-12-25): on Windows, where the last program cannot be written, it is renamed before the link, `app.exe.old-…`,
and deleted once the link is over, or put back where the link failed. A program that is running can be renamed, so it is built again beside it, and
runs on; its old file is deleted by the next build. Where the rename is refused, `dz` tries again for two seconds, as for its
other files (`shared::rename`), and then says that another program has it open, before the linker says it in its own words.
The same for a DLL, and for the program of the Cranelift backend.

Before, each of clang, gcc, `cl` and TCC refused to build a program that is running, clang and gcc with `dz` saying that "the
linker could not find something the program calls".

**Not renamed always**, which was tried: MSVC's linker, which clang uses too, updates the program it finds, and without one each
link after an edit of `examples/roguelike` took 100 ms more (240 for 140 with clang, 280 for 180 with `cl`). So something that
opens the file between the question and the linker's write can still stop a build, a moment that is some milliseconds long.

## Where the code is

| What | Where |
|---|---|
| Moving it aside | `crates/dz/src/shared.rs`, `Aside` |
| The links | `crates/dz/src/cbuild.rs`, `build`, at `_aside`; `crates/dz/src/clif.rs`, `build` |
| Tests | `crates/dz/tests/relink.rs`; `shared.rs`, `a_program_is_moved_aside_for_the_link` |
