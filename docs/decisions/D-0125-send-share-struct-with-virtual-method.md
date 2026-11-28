---
id: D-0125
title: Send and Share of a struct with a virtual method count every struct inheriting it
status: decided
---

**Decided, 2026-11-28, r165: spec §22.2.** The user's call, keeping the rule the fix for a
data race had taken.

**The question.** `Send` and `Share` come from a type's fields (§22.2). A `Box<Base>` of a
base with a `virtual` method may hold any struct inheriting it, whose fields the base's do
not say: an `Rc` or a raw pointer in one crossed to a thread `spawn` started.

**Decided.** Such a base is `Send`, `Share` and free of a `#[main_thread]` drop only if
every struct inheriting it is too.

**What it costs.** One descendant holding an `Rc` keeps the whole hierarchy from crossing,
even where that descendant is never boxed as the base. A generic descendant counts as what
its parameters' bounds allow.

**Not taken.** Following which descendants are really converted to the base, which is
narrower and needs a whole-program fact about conversions; and never letting such a base
cross, which would refuse hierarchies that are safe.
