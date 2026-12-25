---
id: T-1285
title: A format of what a `^T` points at warned in C
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

`println!("{}", p.n)` through a `p: ^Whole` made `int32_t* t = &p->n`, where `p` is a `Whole const*`: clang and gcc warn that
`const` is discarded, which `-Werror`, as CI builds, refuses (invariant 7). `&p.n` written in the program has had a cast since
it was found; the `&` a format puts round its argument was made in a branch of its own, without it.

**Done** (2026-12-25): the same cast there.

## Where the code is

| What | Where |
|---|---|
| The fix | `crates/dz_c/src/lower/exprs.rs`, `expr_value`, `ExprKind::Ref` with `temporary` |
| Test | `tests/run/read_only_pointer_formatted`, with `DZ_CFLAGS=-Werror` as in CI |
