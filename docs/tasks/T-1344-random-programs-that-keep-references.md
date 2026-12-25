---
id: T-1344
title: The random programs keep references in arrays, tuples, optionals, lists and view structs
milestone: M22
status: done
kind: feature
area: tests
filed: 2026-12-25
---

Every hole the audit of references and views found (RV-10 to RV-25) needed a reference inside something, and
`tools/fuzz_mix.py` kept one only in a slot of its own. `kept` makes one of eight holders, ends what it refers to by the list's
name, through a list of `&mut`, in a loop or in the same expression, and reads it one of several ways, or gives it to a function
beside the list.

## Where the code is

| What | Where |
|---|---|
| The statement | `kept`, `tools/fuzz_mix.py` |
| What it calls | `Kept`, `first_of`, `grown_beside_pair` and the rest, in `LISTS` there |

