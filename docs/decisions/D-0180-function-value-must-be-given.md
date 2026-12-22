---
id: D-0180
title: A function value must be given
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-03](../audit-2026-12-22.md#lang-03). Built by T-0793, which writes it into the spec and §21; until then the compiler does what it did.

§5.4 already says a function value is never null (D-0160, D-0167), and one left out was, so calling
it crashed.

**A function type has no default, as a reference has none.** A field, a `let`, a tuple's part or a
union's payload of a function type, `view fn` included, must be given. One that may be missing is
`(fn())?`, and is compared with `none`.

- A struct with such a field that has no `= …` of its own has no default either, so what needs one,
  `take(&mut h.f)` or `List::resize`, is refused; `replace` still works.
- It refuses programs that compile today. Each crashes if the value left out is ever called.
