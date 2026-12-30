---
id: T-1583
title: A state whose type changed is kept, its fields matched by name
milestone: M13
status: open
kind: feature
area: tooling
filed: 2026-12-30
---

The last part of D-0282. Any change to a type of the state starts the program again today, and says which. The types' descriptions (`dz_c/src/hot.rs`) name each field and its type, which is what
matching them needs; the sizes, the drops of fields that went and the defaults of new ones are not in them yet.
