---
id: T-1063
title: Cranelift backend: debug information
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

A program it builds has none: a debugger shows no lines. A panic does say its line and its stack
of calls, which come from the program's own trace frames.

Lines first: the lowering's `Location` of each statement as Cranelift's `SourceLoc`, and a DWARF
line table written with `gimli` (TCC's linker carries it, as it does its own). Then the variables,
from Cranelift's value labels. On Windows a debugger also walks the stack by `.pdata`, which
T-1060 writes without the registers a function saves: enough to walk, not to show a caller
its variables.
