---
id: T-1062
title: Cranelift backend: an edit compiles only what it changed
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

Every build lowers the program and compiles every function it reaches. The C backend's debug
build after an edit lowers and compiles only what the edit reaches (T-0349, T-0424), so this one
is behind it on an edit until it does. A function's machine code depends on its own text, the
types and prototypes it names and nothing else: kept by a hash of those, its bytes and relocations
are used again. The object must then be written and linked whole, which T-1060 measured.
