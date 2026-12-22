---
id: D-0188
title: One program has one module of a name
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-11](../audit-2026-12-22.md#lang-11). Built by T-0791, which writes it into the spec and §21; until then the compiler does what it did.

Two modules of one name, reached by two paths, were merged without a word, and one library ran the
other's code.

**Two modules with the same name in one program are an error when it is loaded**, which names both
manifests. So two versions of a library cannot live in one program; allowing it needs C names for
each package and a way to tell its types apart in messages, and nobody has asked for it.

**`a_b` beside `a::b` is allowed**, though the audit would refuse it: they are different names, and
clash only in the C names and files made from them. That is the compiler's to fix, with T-0790,
which makes C names one-to-one. File names must also differ on a system that ignores case.
