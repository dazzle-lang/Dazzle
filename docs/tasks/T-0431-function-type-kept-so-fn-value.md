---
id: T-0431
title: A function type's !-> is kept, so a fn value and a closure may be fallible
milestone: M12
status: done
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

**Done 2026-12-06 with T-0344 (r213).** `TypeKind::Fn` carries `fallible`, set by `!->`.
`Ty::Fn` needed no flag of its own: its `ret` is `Ty::Fallible(T)`, which is what a call of a
fallible function already has, so a call through the value is fallible with no new path, and a
closure whose expected type is `!->` was already one. Dazzle has no `?`, `catch` or `throw`:
the call is handled by `or`, and a closure's `or return` and `error(…)` go to the closure.
A plain function converts to a `!->` type where it is named, not the other way (T-0344).

**Tests.** A run fixture calling a fallible closure with `?` and with `catch`; an errors file
for a fallible fn given where a plain `view fn` is expected; `typed/` and `typeerrors/` a
case each.

They are `tests/run/fallible_fn_values`, `tests/errors/fallible_fn_as_plain_fn.dz`,
`plain_fn_value_as_fallible.dz` and `fallible_fn_value_unhandled.dz`, `fallible_values_type_check`
in `typed/` and `fallible_as_plain` in `typeerrors/`, plus the parser and formatter corpora.

## Where the code is

| Piece | Where |
|---|---|
| `!->` in a function type | the function type in `crates/dz_parse/src/ty.rs`; `TypeKind::Fn::fallible` in `crates/dz_ast/src/lib.rs`; printed in `dump.rs` and `crates/dz_fmt/src/lib.rs` |
| The type: `ret` is `Ty::Fallible` | the `TypeKind::Fn` arm of type lowering, and `name_of`, in `crates/dz_check/src/lib.rs` |
