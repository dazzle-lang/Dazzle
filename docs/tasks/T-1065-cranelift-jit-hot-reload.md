---
id: T-1065
title: Cranelift JIT: a rebuilt function swapped into a running program
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

`cranelift-jit` puts the same functions into memory. A question of design for the user before any
code: what a reload keeps (statics, regions, threads), what it refuses (a struct whose fields
changed), and how a program asks for it. The runtime as a DLL is what a host and a reloaded module
would share.

The design is settled (D-0282), and `dz dev` does it with the C backend (T-1580): this is the same swap with Cranelift's code, for a faster rebuild.
