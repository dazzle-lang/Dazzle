---
id: D-0276
title: A clone gives a field with no default its value first
status: decided
---

**First, as a constructor does** (the user's call, 2026-12-28). A `clone` begins with a value at its defaults, and a field whose type has
none, a file's handle with a constructor that takes an argument, has nothing to begin with. So the body assigns it at its top level,
before any `return` and before it is read, or it is `DZ0590`; that assignment builds the field and drops nothing. (§6.2)

Rejected: no refusal, and only the first assignment changed. A `clone` that returns early would leave a value of zeros, whose `drop`
runs.
