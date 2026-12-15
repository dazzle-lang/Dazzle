---
id: T-0666
title: Tests sharing an ide.rs fixture race on one folder
milestone: M9
status: done
kind: bug
area: lsp
---

**Found 2026-12-15**, in a whole-suite run: `hover_on_a_reference_to_a_trait_says_it_is_two_words`
failed with "No such file or directory" at `ide.rs`'s `program`, and passed alone.

**What was wrong.** `program(name, src)` wrote a fixture into `dz_ide_<name>_<pid>`, a folder
named for the fixture, not the call, after removing its `src/`. Five tests take `laid_out()`,
the `sizes` fixture, and the harness runs them at once, so one removed `src/` while another
was writing into it or analysing it. A test-only race, red at random, on any system.

**Fixed.** Each call has a folder of its own, a counter added to the name.

**Where the code is**

| What | Where |
|---|---|
| `program`, `laid_out` | `crates/dz_lsp/tests/ide.rs` |
