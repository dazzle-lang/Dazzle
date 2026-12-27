---
id: T-1387
title: `HashMap<&str, V>` is looked up with `&"a"`
milestone: M22
status: open
kind: feature
area: std
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `m.get("a")` on a `HashMap<&str, i32>` is `DZ0501`, "expected `&&str`, found `&str`": `get` takes a `&K`, and `K` is a `&str`. `m.get(&"a")` works, and the help says to write the `&`. `insert("a", 1)`
beside it takes none, so it reads as an inconsistency; a `HashMap<String, V>` has `get_str`. The same for `get_mut`, `contains`, `remove` and `HashSet<&str>`.

Two ways: the `_str` methods on a map whose key is a `&str` too, or a `&&str` parameter that takes a `&str`. The second is a rule of the language, for the user.
