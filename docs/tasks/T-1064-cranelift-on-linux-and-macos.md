---
id: T-1064
title: Cranelift backend on Linux and macOS, x86-64 and aarch64
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

Refused by name today (`dz_clif::compile`). System V's classification of a struct by its eight
bytes, AAPCS64's and Apple's (`abi.rs` has Windows x64's); the runtime's `dz_clif_thread` as it is;
the link through the bundled TCC, whose objects are ELF everywhere. TCC does not make Mach-O
objects readable by the system's linker, so on macOS it links or nothing does, as for the C
backend. Needs a machine or CI of each to be tested on.
