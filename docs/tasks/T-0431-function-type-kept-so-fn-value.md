---
id: T-0431
title: A function type's !-> is kept, so a fn value and a closure may be fallible
milestone: M12
status: open
kind: bug
area: language
where: `crates/dz_parse/src/ty.rs` (the function type: `eat(Arrow) || eat(BangArrow)`, which drops which one it was); `crates/dz_ast` `TypeKind::Fn`; `crates/dz_hir/src/ty.rs` `Ty::Fn`; `crates/dz_check/src/check.rs` `fn closure` (where a closure's result comes from the expected type) and the call of a fn value
---

Found building closures (T-0259) on 2026-12-06. The grammar (spec §20) gives a function type
`( "->" | "!->" ) type`, as a declaration has, but the parser eats `!->` as if it were `->`
and keeps no mark of it: `fn(i32) !-> i32` is the type `fn(i32) -> i32`. So a function
value or a closure cannot be fallible. A fallible function does not convert to it (its
result would lose the error), a closure whose body uses `?` or `throw` has nowhere to send
the error, and a call of the value cannot be followed by `?` or `catch`.

**What it takes.** Compiler work only; the spelling is already the language's.

- `TypeKind::Fn` and `Ty::Fn` carry `fallible: bool`, set by `!->`; it is part of the type's
  identity, printed back as `!->`, and a plain function converts to a `view fn` only when
  both agree.
- A call of a fallible fn value is a fallible call (spec §9), handled as a call of a
  fallible function is: `?`, `catch`, and the error when neither is written.
- `fn closure` in `dz_check` makes the closure fallible when its expected `view fn` type is
  (it reads a `Ty::Fallible` result today, which the parser never produces), and its body's
  `?` and `throw` go to the closure, not to the function around it.
- `dz_c`: a fallible function's C signature already exists for named functions; a fn value's
  pointer type and a closure's lifted function take the same one.

**Tests.** A run fixture calling a fallible closure with `?` and with `catch`; an errors file
for a fallible fn given where a plain `view fn` is expected; `typed/` and `typeerrors/` a
case each.
