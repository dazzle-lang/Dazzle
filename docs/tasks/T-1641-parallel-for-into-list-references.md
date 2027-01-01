---
id: T-1641
title: parallel for into a list of references
milestone: none
status: open
kind: feature
area: concurrency
filed: 2027-01-01
---

`let mut strong = List<&Unit>()`, then `parallel for &u in units into strong { strong.push(&u) }`, is refused (DZ0599): a `List<T>` is `Send` only for a `T` that is no view (`impl<T: Send> Send for List<T>` in `std/collections/list.dz`). A call of a `parallel` block may hand back such a list (§22.3), so it may be sound here too. What has to be shown is that a list of the pass's own, or one the loop writes, is not viewed after the pass. Until then a loop gathers copies, or places in the list. Found with T-0443.
