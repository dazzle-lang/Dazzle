---
id: T-0088
title: An explicit As<T> trait: user-defined conversions written with as
milestone: M12
status: done
kind: feature
area: language
---

**What is missing.** `ImplicitAs<T>` (D-0089) gives a type a conversion the compiler makes on
its own, for arguments only. There is no way to give a type a conversion that is *written*:
`x as T` works for the numbers, `"x" as cstr`, `c as str` and pointers, all built into the
compiler (§10, §5.3), and nothing else. So a conversion that should never be silent, or one
wanted outside an argument (a `let`, a `return`, a field), has to be an ordinary method with a
name of its own: `tint.to_rl()`, `v.to_vec2()`, each spelled differently.

**Why it matters.** `as` is already how Dazzle says "convert this": readers look for it, and
it is the explicit half of what `ImplicitAs` is the implicit half of. Carbon, where the name
came from, pairs them the same way: `As(T)` is what `x as T` calls, and `ImplicitAs(T)`
extends it. One spelling for every conversion would also give the help in
`implicit_as_help` ("convert it yourself") something concrete to suggest: `name as cstr`.

**What it would take.** A design decision first:

- `pub trait As<T> { fn convert(&self) -> T }` in `std`, and `x as T` calling it when no
  built-in cast applies. Does `ImplicitAs<T>` require `As<T>` (Carbon's choice, so every
  implicit conversion can also be written), or are they independent?
- The orphan rule already counts a trait's arguments (D-0087), so `impl As<Vec2> for
  rl::Vector2` belongs with `Vec2` as `ImplicitAs` does.
- A built-in cast must keep winning: `n as i64` is never a trait call, and §5.1's numeric
  rules do not change.
- Unlike `ImplicitAs`, the result may be kept (`let c = name as cstr`), so a conversion that
  borrows needs the same view-of-a-temporary check `as_cstr()` has (`DZ0407`, §6.5).

Then: the checker's `as` (`check.rs`, the cast arm), §10's cast table, §7.2, §14.4, a §21
row, and a case each in `typed/` and `typeerrors/`.

**Decided 2026-12-06 (the user):** **yes**: `As<T>` in `std`, called by `x as T` when no built-in cast applies, and **`ImplicitAs<T>` requires `As<T>`** (Carbon's choice).

**Done 2026-12-21, r303.** `x as T` becomes `As::convert` on `x`, a borrowed receiver, where
no cast of the language's own applies; an argument that converts on its own calls the same
`convert`. It is the call node `ImplicitAs` already made, so ties, moves, monomorphization and
the C needed nothing new, and a view it returns is held to `DZ0407` and `DZ0413` as
`as_cstr()`'s is. It works through a bound (`s as T` with `S: As<T>`, or `ImplicitAs<T>`) and
in a trait's default body. The helps say what to write: `... as &cstr` where an argument would
have converted, and `convert` belonging in the `impl As<T>` where an `impl ImplicitAs<T>` still
has it.

Found on the way and fixed, since it is the first thing one would write with `as`: a view of a
`format!`, `let c = format!("{}", n).as_cstr()`, was accepted and dangled. `viewed_temporary`
did not count a `Formatted` as a value made in the statement.

**Chosen without the user**, each to be confirmed:

- **`ImplicitAs<T>` has no method of its own.** `trait ImplicitAs<T> : As<T> {}`, so a type
  has one conversion to `T` and the silent and the written one cannot differ. Every `impl
  ImplicitAs` had to gain an `impl As` whatever was chosen, since a required trait needs an
  implementation of its own (§7.6); this way `convert` moves to it rather than being written
  twice. The alternative keeps `convert` in both.
- **An `As<T>` for a cast the language already makes is accepted, and `as` does not call
  it**: `impl As<i32> for Colour`, an enum. A bound still reaches it, so `s as i32` in a
  generic body and `c as i32` can differ, and so can an argument converted through its
  `ImplicitAs<i32>`. **Open question:** should such an `impl` be refused, or warned about?
- **The numbers implement no `As`**, so `S: As<f32>` is not met by an `i32`. **Open
  question:** should a bound accept the language's own casts?
- **An untyped literal converts as its default type** (`2.5 as Feet` asks `f64`), as a
  method's receiver does, even where only `f32` has the `As`.
- **A `static` may not start as one** (`DZ0553`), since it runs a program's code, where §7.7
  allows constructors alone.

**Not done:** a view of an owner made by an `if`, a `switch` or an `or`, `(maybe() or
String("c")) as &str`, is accepted and dangles, as it does with `.as_str()`: it is older than
this. T-0770 has it, fixed.

**Placement:** no program's values moved. The corpus snapshot gained the new fixture's two
rows, a `String` and a copied `List` that a `convert` returns, on the heap as "returned"; what
T-0170 waits for is still true of a written conversion.

**Where the code is**

| Piece | Where |
|---|---|
| `x as T`: the language's own casts, then `As<T>` | the `ExprKind::Cast` arm, `builtin_cast`, `written_as` and `refused_cast` in `crates/dz_check/src/check.rs` |
| The call of `convert`, written or not | `converted`, which `written_as` and `implicit_as` share, in the same file |
| The help where a type did not convert | `implicit_as_help`, in the same file |
| A method that belongs to a required trait's `impl` | `check_impl_conformance`, in the same file |
| The traits, and `std`'s conversions | `crates/dz_project/src/std/core/as.dz`, `core/implicit_as.dz`, `text/string.dz`, `text/string_32.dz`, `io/path.dz` |
| A kept view of a temporary | `kept_view` and `viewed_temporary` in `crates/dz_flow/src/lib.rs` |
| Tests | `tests/run/written_as`, `tests/run/implicit_as`, `tests/errors/as_*`, `tests/errors/implicit_as_*`, r303's sections of `typed/` and `typeerrors/` |
