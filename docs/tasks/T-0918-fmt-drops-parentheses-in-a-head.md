---
id: T-0918
title: '`dz fmt` takes the parentheses off a struct literal in the head of an `if`, a loop or a `switch`'
milestone: M8
status: done
kind: bug
area: formatter
---

`if let &x = (Pair{ a: 1 }).a {` was printed without its parentheses, and the file no longer parsed: a `{` right after a head begins the block. The same in `while`, `for`, `switch` and `case`. Found on 2026-12-22, formatting the drop ledger (T-0873).

**Done** (2026-12-22): The printer knows when it is in a head (`Printer::in_head`), where a struct literal keeps its parentheses, unless brackets around it make one legal again, as the parser has it. `tests/fmt/heads.dz` has every kind of head.
