---
id: T-0778
title: What the checker decides by itself is written in the typed tree: an array taken as a slice, and one way to walk it
milestone: none
status: open
kind: feature
area: checker
---

From the review of 2026-12-22 (T-0776). Some of what the checker decides is worked out again by
the phases after it, each in its own way, and they have disagreed:

- **An array taken as a slice** where no `&` is written is no node of the tree. `dz_flow`
  (`arrays_sliced`) and `dz_c` (`coerce`, `settled`) each find it from the types on both sides.
  T-0769 and T-0771 came of that, and the first fix of T-0769 did too.
- **What type a call's parameter has** is answered by `callee_sig` in `placement.rs`, `param_ty`
  in `rc_writes.rs`, `call_signature` in `ties/body.rs` and again in `dz_c`.
- **The expressions directly under an expression** are listed by three functions named
  `children` in `dz_flow` (`no_heap.rs`, `release.rs`, `storing.rs`), and by walks of their own
  elsewhere.

Wanted: a conversion the checker makes is a node of `dz_hir`, `dz_hir` has the one list of an
expression's parts, and a call's signature at its types has one function. Before the Cranelift
backend (T-0343), which would otherwise be one more phase guessing.

A new node changes `hir_typed`'s snapshots and every phase's `match`, so it is one task by
itself, checked as T-0777 says.

## Where the code is

| What | Where |
|---|---|
| The tree | `crates/dz_hir/src/lib.rs`, `ExprKind` |
| Where the checker converts | `crates/dz_check/src/check/coerce.rs`, `expect` |
| Who guesses | `crates/dz_flow/src/ties/body.rs` (`arrays_sliced`), `crates/dz_c/src/lower.rs` (`settled`) |
