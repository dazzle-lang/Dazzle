---
id: T-0472
title: The runtime defines dz_overflow_text under a sanitizer, where nothing reads it
milestone: M12
status: done
kind: bug
area: codegen
---

**Done 2026-12-07.** T-0393's runtime defined `dz_overflow_text`, the message a stack
overflow prints, everywhere, but on POSIX under AddressSanitizer or ThreadSanitizer it
installs no handler (the sanitizer's own reports the overflow better), so nothing read it.
Built with `DZ_CFLAGS="-fsanitize=address,undefined"`, clang and gcc both warned
`unused variable 'dz_overflow_text'` (`-Wunused-const-variable`) on `dz_rt.c`, and with
`-Werror` the build failed: generated C must be warning-clean (CLAUDE.md, invariant 7). CI's
sanitizer jobs build without `-Werror`, so they passed. Found running T-0471's run test
under the sanitizers. It is now defined only where a handler writes it, on Windows or when
no sanitizer is on.

## Where the code is

| What | Where |
|---|---|
| The stack overflow handler and its message | `crates/dz_c/src/runtime.rs`, after `dz_lasting_utf8` |
