---
id: T-1592
title: "`Directory` as a value: `Directory(\"saves\")`"
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-30
---

From the user, 2026-12-30: a `Directory` "is also a struct, that contains information about a directory" (D-0283). It holds nothing today: `Directory::create(path)`, `remove(path)` and `list(path)` are functions of the type.

What a value of it would do that a `Path` does not is the owner's to say before it is built. Two uses: a folder kept open, whose files are then found though it is moved, and one read an entry at a time where `list` gives them all at once.

## Where the code is

| What | Where |
|---|---|
| `Directory` | `crates/dz_project/src/std/io/directory.dz` |
