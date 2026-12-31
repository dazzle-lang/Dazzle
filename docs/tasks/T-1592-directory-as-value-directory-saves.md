---
id: T-1592
title: "`Directory` as a value: `Directory(\"saves\")`"
milestone: M12
status: dropped
kind: feature
area: stdlib
filed: 2026-12-30
---

**Not built, by the user's decision, 2026-12-31:** `Directory` stays as it is, functions reached by `Directory::` that hold nothing, as C#'s `Directory` is.

From the user, 2026-12-30: a `Directory` "is also a struct, that contains information about a directory" (D-0283). It holds nothing today: `Directory::create(path)`, `remove(path)` and `list(path)` are functions of the type.

What a value of it could do that a `Path` does not, if it is asked for again: a folder kept open, whose files are then found though it is moved, and one read an entry at a time where `list` gives them all at once.

## Where the code is

| What | Where |
|---|---|
| `Directory` | `crates/dz_project/src/std/io/directory.dz` |
