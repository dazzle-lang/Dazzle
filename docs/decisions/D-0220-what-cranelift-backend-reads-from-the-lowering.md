---
id: D-0220
title: What the Cranelift backend reads from the lowering
status: open
---

**Open: the user has not decided it.** Raised by [T-1060](../tasks/T-1060-cranelift-vertical-slice-whole-program-windows.md),
which had to take one to begin.

`dz_c` lowers a program to pieces, each named: a function, a helper, a type, a table. What is in a
piece is C text, and the tree it is printed from is C text at its leaves (a type is its name, a
cast is a string). A second backend can:

- **Read the pieces' C**, the small regular part of C that `dz_c` writes, with a strict reader that
  refuses what it does not know, and compile that. Nothing in the C backend changes, everything it
  builds is reachable, and one meaning is written once. It costs a reader that follows what `dz_c`
  writes, and time to print and read text (T-1060 has it).
- **Turn the lowering into data first**, and lower that to both. What the design has wanted
  since T-0338. Nothing of Cranelift would run until most of `dz_c` had changed.
- **Lower from `dz_hir` and `dz_mono` directly**, with a second copy of what drops, defaults, checks
  and placement mean. Two copies that must agree, of the part of the compiler with the most rules.

**Taken for now: the first**, with the second as a stage after it (T-1066): each kind of text that
becomes data takes a part of the reader away. It is the easiest to undo, since it is a crate that
nothing else uses.
