---
id: T-0761
title: `static X: List<T> = List<T>()` is refused, though a struct whose field default is `List<T>()` is accepted
milestone: none
status: done
kind: design
area: language
---

Found 2026-12-20 in a game's texture cache and sprite-config cache. A design for the user,
since it is §7.7's rule.

**What it is.** A static that starts as an empty list is refused, while the same list as a
struct field's default is accepted and built at the same moment:

```dz
static NAMES: List<String> = List<String>()
// error[DZ0553]: `NAMES` must be built from constants ... computed when the program starts

struct Names { pub items: List<String> = List<String>() }
static NAMES2: Names = Names{}       // accepted, and NAMES2.items is the same empty list
```

The game wrote the second form twice, as `TextureCache` and `ConfigCache`, each a struct with
one field only to get past DZ0553. Its users then write `NAMES2.items` everywhere instead of
`NAMES`.

**Why it is this way.** §7.7 allows "literals, `const`s, `null`, `none`, a function's name,
and struct, array, tuple and variant literals of those", plus `Atomic`, `Mutex` and `Once`
of those. A constructor call is not among them. But the next bullet says a struct literal's
field defaults may call constructors, and every such static "is built when the program
starts, in a fixed order" (D-0094, the order T-0166 settled). So the rule's reason (no code
runs in an order the program cannot see) is met by the wrapper. It would be met by the
direct form too, built at the same point in the same order.

**Why it matters.** Not much: the wrapper works, and DZ0553's help says to fill the static in
from `main`. But a cache, a registry or a list of loaded things is a game's commonest static,
and its natural spelling is refused. The way around it (a one-field struct) is not in the
help, so a writer either finds it by trying or moves the list into `main` and passes it
everywhere.

**What it would take.** The options:

1. **Allow a call of a type's constructor whose arguments are constants** (`List<T>()`,
   `HashMap<K, V>()`, `String()`) in a static's initialiser.
   - Built when the program starts, in §7.7's order, as a field default is.
   - A §7.7 change, a §21 row and the check in `dz_check` that reports DZ0553.
   - Recommended: it gives the wrapper's meaning without the wrapper.
2. **Keep the rule, and name the way around it in DZ0553's help.** "or make it a field with
   that default of a struct, and the static that struct's literal, `Wrapper{}`".
   - Compiler work only.
3. **Make an empty `List<T>()` a constant** (no allocation, the same bits every time) and
   accept it as one.
   - Narrower than 1. Needs each such constructor marked as constant-buildable, which is a
     `const fn` in all but name.

## Done (2026-12-20)

Option 1, the user's call: a static may start as any type's constructor called with values a
static may start as, `List<String>()`, `HashMap<String, i32>()`, `String()`, where only
`Atomic`, `Mutex` and `Once` were before. It is built when the program starts, in §7.7's
order, by the path that already built those and field defaults; nothing in `dz_c` changed.
A function's call, or a constructor given one, is still DZ0553 (`typeerrors/`'s
`MUTEX_FROM_A_CALL` and `ATOMIC_FROM_A_CALL`). §7.7, r301, DZ0553's help and `dz explain`,
the tour's threads page. `tests/workspace/typed/`: `TYPED_REGISTRY`, a `List<i32>` static
pushed to. Run with gcc and clang over `List`, `HashMap` and `String` statics.

## Where the code is

| What | Where |
|---|---|
| what a static may start as | `crates/dz_check/src/check.rs` `is_static_initialiser` |
| the error | `crates/dz_check/src/check.rs`, the `ItemKind::Static` arm of item checking |
