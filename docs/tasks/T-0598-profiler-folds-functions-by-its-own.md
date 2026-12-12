---
id: T-0598
title: The profiler folds functions by its own rule, not by what the C compiler inlines
milestone: none
status: done
kind: design
area: tooling
---

Spec §16.7 says the profiler folds into its caller the functions the C compiler inlines. The
profiler's own output says "a function of under 40 expressions, or `#[inline]`", and folds
them in debug builds too. Decide which is right and make the other match.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The spec follows the profiler (the user's call): its entries and exits are written into the C
before the C compiler decides what to inline, so the profiler cannot know what was inlined.
Since r258 §16.7 gave the profiler's rule, under 40 expressions or `#[inline]`, but still said
the reason was that "the C compiler inlines those", which a debug build's does not. It now
says they are left out in every build because they are what an optimised build copies into
each calling file to be inlined (§16.5), so a debug build's profile names the same functions
as an optimised one's.

| Where | |
|---|---|
| `docs/spec/16-code-generation.md`, §16.7 | what is timed |
| `crates/dz_c/src/lib.rs`, `copied_body`; `lower::small_body` | the 40-expression rule |
