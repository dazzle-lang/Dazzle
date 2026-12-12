---
id: T-0601
title: §1's principle that a line which allocates says so does not fit placement
milestone: none
status: open
kind: design
area: language
---

Spec §1, principle 1: "If a line of Dazzle allocates, it says so." With compiler placement
(§14.6), `xs.push(v)` allocates and says nothing, and no program names an allocator. The
principle needs rewording, perhaps as "you can always see where a line's memory comes from":
the editor and `dz placements` show it.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
