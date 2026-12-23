---
id: T-0869
title: Smaller build and packaging points
milestone: none
status: done
kind: bug
area: build
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-73](../audit-2026-12-22.md#aud-73): **low**, read unless marked. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz/src/files.rs`, about line 84

## Done (2026-12-23)

- **CMake that cannot say a library's defines** is a warning now, where the library has no pkg-config file either.
- **A fetched module's paths** stay inside its checkout (`DZ0004`, §3.2, r350).
- **`[build] files`**: a read-only file is copied over its last copy. **A plain `dz run`** keeps the last profile.
- **CI** runs the suite with `--no-fail-fast`. The examples' tests name the packages when OpenGL's or X11's headers
  are missing, tried on no Linux machine without them. The installers had been corrected already.
- **Left to the user**: a short CI job for changes to `docs/` and `tools/`, which CI skips by their rule.
