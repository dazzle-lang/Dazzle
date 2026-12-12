---
id: T-0601
title: §1's principle that a line which allocates says so does not fit placement
milestone: none
status: done
kind: design
area: language
---

Spec §1, principle 1: "If a line of Dazzle allocates, it says so." With compiler placement
(§14.6), `xs.push(v)` allocates and says nothing, and no program names an allocator. The
principle needs rewording, perhaps as "you can always see where a line's memory comes from":
the editor and `dz placements` show it.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

The user's call: the old wording was out of date. Principle 1 no longer says "no hidden
allocations" or "if a line of Dazzle allocates, it says so". It says you can always see where
a line's memory comes from: the compiler places each value in a region, an arena or on the
heap (§14.6), the editor shows it on hover and `dz placements` for a whole program, and what
is freed is freed at a known point (§6). Nothing else in the repository or the site's
handwritten pages made the claim; `examples/miniaudio/README.md` said "no hidden
allocation" of its callback, and now says that nothing in `fill` allocates. No program's
meaning changes, so it is no revision.

| Where | |
|---|---|
| `docs/spec/01-design-principles.md` | principle 1 |
