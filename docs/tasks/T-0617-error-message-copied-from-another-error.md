---
id: T-0617
title: An error message copied from another error changes once its slot is reused
milestone: none
status: open
kind: design
area: runtime
---

§9.2 keeps an error's formatted message in one of four static slots; the fifth error built
takes the oldest one's slot, and reading a message whose slot was reused panics, except in
shipping builds, which read whatever the slot now holds. Two holes:

- **A copied message is never checked.** "What is assigned to `message` is static text: …
  or another error's message", and "a message the program assigned is its own and is never
  checked against the slots". So a message copied from an error whose text is in a slot
  silently becomes another error's text, in every build, four errors later. That breaks §5.3's
  promise that a `&str` does not change.

  ```dz
  let e = parse(x) or { e -> e }      // its message is in a slot
  kept.message = e.message            // allowed, never checked again
  // four error(...) calls later, kept.message reads another error's text
  ```

- **The slots are per thread, and the spec does not say so.** The runtime's slots are
  `_Thread_local`, and the stale-read check compares only with the reading thread's own. An
  error a `parallel` worker made and another thread reads later is never checked, and reads a
  buffer the worker may be rewriting.

**To settle (the user's call):** keep the stamp check in every build and give a fixed "(message
lost)" in place of another error's text; make a copied `e.message` carry its slot's stamp, or
refuse copying it into `message`; say in §9.2 that slots are per thread, and what an error read
on another thread gives.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `crates/dz_c/src/runtime.rs`, the error slots (about line 1661) | the `_Thread_local` slots and the stamp check |
| `docs/spec/09-errors-and-absence.md`, §9.2 | the rule |
