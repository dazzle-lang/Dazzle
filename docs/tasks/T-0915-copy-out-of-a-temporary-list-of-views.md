---
id: T-0915
title: `words(text)[1]` is refused as a view of the list, though it is a copy of the view in it
milestone: M12
status: open
kind: bug
area: ownership
filed: 2026-12-22
---

Found on 2026-12-22, doing T-0910: for `fn words(s: &str) -> List<&str> in s`, `let w = words(t)[1]` is `DZ0407`, "keeps a view into a `List<&str>`". `w` is the `&str` that was in the list, which points into `t`. `let w: &str = words(t).first() or return` is accepted, and right.

Since T-0910 the ties check ends each such value itself, so `DZ0407` (`viewed_temporary`, `crates/dz_flow/src/lib.rs`) may only be needed for its wording: where the ties check finds the view alive, it should say nothing.
