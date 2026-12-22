---
id: D-0186
title: Whether statics are dropped at exit
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-09](../audit-2026-12-22.md#lang-09). T-0799 waits for it.

Behind T-0799 (AUD-16). T-0163 made statics drop at exit. That is unsafe while another thread runs.

**The audit suggests: keep it only for the simple case**, `main` returning or exiting on the main thread with no other thread alive, and say in §7.7 that otherwise statics are not dropped. Rust never drops them. A program that must flush something should do it itself.
