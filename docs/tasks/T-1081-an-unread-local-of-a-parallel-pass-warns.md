---
id: T-1081
title: The C of a `parallel for` warns of a local nothing reads
milestone: M19
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found while building `#profile`, 2026-12-24. `let _s = format!("{}", x)` in a pass of a `parallel for`
made clang and gcc warn "variable '_s' set but not used", which breaks invariant 7 and which CI's
`-Werror` refuses. In a function's own body the same local was marked `DZ_UNUSED`: a pass is printed
as a C function of its own, and that print was given no list of the locals Dazzle never reads.

Both prints now ask `unread()` for it. The case is in `tests/run/parallel_for`.

## Where the code is

| What | Where |
|---|---|
| The locals never read | `unread` in `crates/dz_c/src/lower.rs` |
| Marking them in the C | `print_marked` and `mark_unused`, there |
