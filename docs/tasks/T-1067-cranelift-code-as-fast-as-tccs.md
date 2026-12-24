---
id: T-1067
title: Cranelift backend: small functions inlined, and thread statics by a register
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

What is left of the speed of its debug builds once T-1060's numbers are read:

- `#[inline]` functions, and the runtime header's, are calls: Cranelift inlines only what its user
  asks it to (`Context::inline`, in the version used);
- a function that names a thread static asks the runtime for its thread's block with a call at its
  top; every function that keeps a trace frame does, which in a debug build is most of them. The
  runtime's block through Windows' `gs` register, or the frame's head handed from caller to callee,
  would save it.
