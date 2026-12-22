---
id: D-0181
title: Comparing a handle with `null` through a reference
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-04](../audit-2026-12-22.md#lang-04).

`children[i] == null` on a `List<Box<Node>>` is DZ0514, "cannot compare `&mut Box<Node>` with `^mut {unknown}`", with the wrong help "cast one side". `kept[i] == none` on a list of optionals works (§9.4, D-0141).

**The audit suggests: allow it.** It is the same question for a handle.
