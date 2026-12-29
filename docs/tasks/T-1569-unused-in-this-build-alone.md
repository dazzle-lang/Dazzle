---
id: T-1569
title: A name only another build reads is warned of as unused
milestone: M12
status: open
kind: feature
area: diagnostics
filed: 2026-12-29
---

`let n = count()` read only inside `#if DEBUG { … }` is a warning, an unused variable, in a release build, and so is a parameter. The reader is told of nothing they can mend. Found with T-1568, 2026-12-29.

A dependency used only in a branch left out is no longer warned of (T-1104), by looking for its name in the text left out: the same would do here.

## Where the code is

| What | Where |
|---|---|
| The warning | `crates/dz_flow/src/unread.rs` |
| What is left out, and a dependency's name looked for in it | `Dropped`, `crates/dz_driver/src/cfg.rs`; `withdraw_used_dependencies`, `crates/dz_driver/src/lib.rs` |
