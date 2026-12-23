---
id: D-0196
title: What a release that changes the language does for modules made for an older one
status: decided
---

**Decided by the user, 2026-12-23**, for 0.6. They asked what becomes of a library when a release removes
a keyword, or refuses code found to be unsafe. A module's `dazzle` line (D-0195) is a minimum, so it
does not stop a newer Dazzle from reading the module; it says which one the module was written for, and
the newer one uses that:

1. **A module made for an older release that does not build says so once**, above its errors: which
   Dazzle it was written for, which this is, and to look for a newer version of it. One that builds
   says nothing. (T-0937)
2. **What a release removes** is still accepted in a module for an older one, or `dz fix` rewrites it,
   as each removal decides. (T-0938)
3. **What a release gives another meaning** is a warning in a module for an older one, or keeps its old
   meaning there, as each change decides. It is the case that matters most: the module builds, and does
   something else. (T-0939)
4. **Code found to be unsafe is refused whatever the line says.** The module has to be fixed.

**Not chosen: an end put on every module,** `<0.6`, by default. It would refuse the libraries that still
work at each release, and the ones that do not would still need a new version.

A module with no `dazzle` line gets the first only in part: there is no telling what it was made for.
