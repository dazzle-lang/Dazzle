---
id: T-1196
title: A cast to a header's function pointer typedef vouches for it once
milestone: M22
status: open
kind: feature
area: interop
filed: 2026-12-24
---

D-0235, the owner's yes of 2026-12-24, for later. `unsafe { p as gl::PFNGLCLEARPROC }` should give a function that is safe to
call, since the cast is where the program vouches that `p` is of that type. It gives an `unsafe fn(…)` today, as every type the
header's own declarations have is one, so a loader written in Dazzle writes each signature by hand to get a plain `fn(…)`.

What it needs: the typedef's name in a cast to mean another type than it means in a field or a parameter, where C filled it. What
`let f: gl::PFNGLCLEARPROC` is, written by itself, is to be said too.

## Where the code is

| What | Where |
|---|---|
| a C function pointer's type | `crates/dz_check/src/lib.rs`, `foreign_ty`, `CType::Fn` |
| a typedef's name | `crates/dz_check/src/lib.rs`, `DeclKind::TypeName`, an `ItemSig::TypeAlias` |
| what a cast gives | `crates/dz_check/src/check/exprs.rs`, `ExprKind::Cast` |
