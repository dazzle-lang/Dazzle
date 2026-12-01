---
id: T-0260
title: A program's drops depend on whether the C++ compiler elides a copy
milestone: M21
status: done
kind: feature
area: codegen
where: `crates/dz_cpp/src/lib.rs` (`struct_literal`'s last form and `union_literal`, built through `build_ctor`, declared by `struct_decl` beside the `fields_tag` constructor and by the union's emission beside `union_method_decls`; `aggregate_gap_defaults`); `crates/dz_cpp/src/runtime.rs` (`build_tag`, `take` and `empty_after`); the test `drops_do_not_depend_on_copy_elision` in `crates/dz/tests/run.rs`. A `return` of a named local: `return_expr`, which moves every local that is not plain data (D-0143)
---

## Done (2026-12-01): a returned local, by the user's call (D-0143, r184)

Of the three choices below the user chose the first: a returned local is always moved, and
its `drop` runs at its defaults, as §6.4 and §6.5 already said. `return_expr` now writes
`return ::dz::rt::mv(l)` for every local that is not plain data, where before it did so only
for a type with no `impl Clone`: with one, it wrote `return l;`, which clang++ elided with one
`return` and not with two. `drops_do_not_depend_on_copy_elision` gains a function of each
shape, and fails without the change. No `tests/run` program's output changed.

## Done (2026-12-01): every copy the generated C++ made

Reproduced on MSVC 14.51 with `/Zc:nrvo-`, since `/permissive-` turns NRVO on by itself
from 17.4: the five programs each printed their extra `drop`. Fixed by emitting no named
value where the program has none, the first of the two ways below:

- **A literal that sets its fields one by one** (a type with a `drop`, a `copy`, a base or a
  user constructor; any union) is built where it goes, `T{::dz::rt::build_tag{}, [&](T& t)
  { t.f = …; }}`, through a constructor every such type now declares: it builds `T` (from
  `no_payload` and a tag, for a variant built in place) and runs the function on it.
- **An aggregate literal with a field left out** spells that field's default, so it is
  built by position, wherever the type has something to drop. This also removed two drops
  clang++ printed with elision on: the field's default destroyed by the assignment over it,
  and the value assigned, moved from.
- **The runtime's `take`**, a move of a copyable value and how `drop_static` takes a static,
  builds its result straight from the source and resets the source after, in a destructor.

Every `tests/run` program, built by `cl` with `/Zc:nrvo-`, prints its `expected.txt`, and
`drops_do_not_depend_on_copy_elision` builds one program with elision on and off, on any
compiler. `/Zc:nrvo` is still passed, so `cl.exe` builds what clang++ and g++ build.

**Still open, and the user's to decide: a function returning a named local.** `fn made() ->
Loud { let l = Loud{ id: 1 }; return l }` is `return l;`, which C++ elides by NRVO or does
not. With it, `l` is the result and is never dropped; without it, `l` is moved from and its
`drop` runs at its defaults, as §6.5 says a moved-from value's does. clang++ applies it where
one local is returned and not where two are (`if c { return a } return b` prints `drop 0`
for the one returned), so the line depends on the shape of the function, not only on the
compiler. `std`'s `replace` (and so `take(&mut x)`) ends in `return old` and is one such
function. Choices: a returned local is the result and is never dropped, which C++17 cannot
promise for every shape; or it is always moved from and dropped, `return take(l)`, which costs
every such return a move and a reset and gives up NRVO; or §6.5 stops promising when a drop
runs on a moved-from value, which makes the line no one's to count.

Found by T-0254 on 2026-11-19, building every `tests/run` program with `cl /Od`. Five of them
(`optionals`, `loops`, `moves`, `generic_methods`, `statics`) printed one `drop` more than
`expected.txt`, always of a value at its defaults: `drop 0`, `drop '' 0`.

The generated C++ makes objects the Dazzle program does not have. `let t: Token? =
Token{ id: 3 }` becomes `[&] { Token _dz_lit27{}; _dz_lit27.id = 3; return _dz_lit27; }()`.
Returning a named local is elided only by NRVO, which C++17 allows but does not require.
clang++ and g++ always apply it, even at `-O0`, so the expected outputs were written against
them. `cl.exe` applies it only at `/O2`, or with `/Zc:nrvo` (MSVC 17.4 and later). Without
it, `_dz_lit27` is moved from, and its destructor runs the program's `drop` on the
reset value.

T-0253 passes `/Zc:nrvo`, and with it all five match. But the output still rests on a
choice C++ leaves to the compiler, and a `drop` that prints, counts or frees makes that
choice visible. Two ways to stop relying on it:

- emit no named local where a prvalue would do: a struct literal built by position (T-0222
  did this where it could), or built into its destination;
- or have a move made by the generated C++, as opposed to one the program wrote, leave
  nothing for `drop` to run on.

The first keeps the generated code closer to the program. Either should come with a test
whose expected drops come from the program, not from a compiler's elision.
