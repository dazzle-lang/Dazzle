---
id: T-0913
title: `-> &Self` in a struct's own method reaches the backend unresolved
milestone: M12
status: open
kind: bug
area: codegen
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0910: `pub fn me(&self) -> &Self in self` in a plain struct passes `dz check`, and `dz run` says `DZ0801`, "the type SelfTy: the C backend does not build this yet".

It should be the struct's type, as `-> Self` is, or be refused by the checker.
