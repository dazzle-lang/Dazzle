---
id: T-1124
title: Lending what may not be replaced is a `view struct`
milestone: M22
status: done
kind: feature
area: checker
filed: 2026-12-24
---

From [GAME-54](../audit-game-2026-12-24.md#game-54), answered by the owner on 2026-12-24.

The owner asked how; no feature is needed. A `view struct` over the raw pointer, with methods of its own, cannot be given to `replace` (`DZ0517`), and one assigned over another frees nothing. Run on 2026-12-24. What is left is to say so where a binding's author looks: the page on wrapping a C library, and §15.

## Built

§15.2, "A binding for a library with handles", says it, with the `view struct` over a raw pointer written out. `tests/run/lent_handle` runs that shape: two lent handles, one assigned over the other, nothing freed; `tests/errors/lent_handle_not_replaced.dz` holds `replace` and `take` to `DZ0517`.

T-1137 found that this advice, with no `tie`, let a program keep the `view struct` past what lent it, with nothing checked. The section, the test and the error it names have one now; whether one with none should be allowed is D-0240.

The website's page on wrapping a C library is in its own repository, and still to say it.
