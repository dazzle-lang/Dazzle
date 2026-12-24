---
id: T-1061
title: Cranelift backend: calls into C libraries
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

A program that names a C library's function is refused today, by its name. What it needs:

- the types and prototypes of an imported header as `dz_clif`'s `Types`, from what
  `dz_cppimport` read;
- struct by value on the system's convention (`abi.rs` has Windows x64's);
- `...`: on Windows x64 a float argument in both kinds of register, which a call indirect through
  a signature of its own gives;
- a macro of a header, or a `static inline` function: compiled by TCC into a small object beside
  the program, as `wrap.rs` does for C++;
- the libraries themselves built and linked as the C backend's TCC build does (`dlls.rs`).
