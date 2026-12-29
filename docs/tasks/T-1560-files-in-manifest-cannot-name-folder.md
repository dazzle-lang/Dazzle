---
id: T-1560
title: files in a manifest cannot name a folder outside the project
milestone: M12
status: open
kind: feature
area: tooling
filed: 2026-12-29
---

Asked for by a real project, 2026-12-29, to be noted and not built before the owner says so. `files = ["../data"]` is refused, `DZ0004`, so a program in a folder of its own cannot take along data that several of them share one folder up.

**The refusal is meant**: §16 says that a path out of the project is refused, and that what `files` names is found at the same relative path beside the program, which `../data` is not. Allowing it asks for a name to find it by, such as
`{ from = "../data", to = "data" }`.
