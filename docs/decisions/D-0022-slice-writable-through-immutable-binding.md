---
id: D-0022
title: Is a slice writable through an immutable binding?
status: decided
revised: r99 (D-0093)
---

**Revised since, by r99 (D-0093):** the two are spelt `&[]T` and `&mut []T`; a bare `[]T` or `[]mut T` is `DZ0577` (§5.3). The rest is the decision as it was made; the spec is what the language is now.

**Neither — writability moves into the type.** `[]T` is a read-only view and `[]mut T` a writable one, standing to each other as `&T` and `&mut T` do. Following the binding was rejected because a slice is a view, so the binding says nothing about the elements (§5.3)
