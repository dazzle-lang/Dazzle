---
id: D-0181
title: Comparing a handle with `null` through a reference
status: decided
---

**Decided by the user, 2026-12-24: spec §14.5.** Raised by the audit of 2026-12-22,
[LANG-04](../audit-2026-12-22.md#lang-04). Built by T-1031.

**`== null` and `!= null` ask a handle the same through a reference to it**: `children[i] == null` on
a `List<Box<Node>>`. It was `DZ0514`, "cannot compare `&mut Box<Node>` with `^mut {unknown}`", with the
wrong help "cast one side", while `kept[i] == none` on a list of optionals works (§9.4, D-0141), and it
is the same question.
