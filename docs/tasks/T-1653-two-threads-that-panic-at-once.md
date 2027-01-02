---
id: T-1653
title: Two threads that panic at once write over each other's lines
milestone: none
status: open
kind: bug
area: threads
filed: 2027-01-02
---

Found while checking T-1640. When two passes of a `parallel for` panic at the same moment, each thread writes its own message, a line at a time, and the lines come mixed:

```
panic: 250 + 20 does not fit in `u8`
panic: 240 + 20 does not fit in `u8`
  at src/main.dz:4:9
  `wrapping_add` is for a wrap that is meant
stack, innermost first:
  game::on start at src/main.dz:3
  at src/main.dz:4:9
  `wrapping_add` is for a wrap that is meant
```

The first to panic is known (`dz_panic_first`, `crates/dz_c/src/runtime/start.c`) and only its message is kept for the log and the message box. `dz_say` still writes what
the others say to the error stream. Any panic does it, an index out of bounds too. Either the others say nothing, since the program ends with the first, or each message is written whole.
