---
id: T-0381
title: A C function pointer is a non-optional fn, yet zero by default
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-07** (r224), but for one case brought back to the user, below. A C function
pointer in a field, a parameter or a result is `(fn(…))?`: a literal or a `let` with no value
leaves it `none`, which C sees as null, and calling one is `or` or `if let`; `(cfg.on_tick)(3)`
is refused (`DZ0503`). In the C output an optional of a plain `fn` is the pointer itself,
null for `none`, so a C struct's layout is unchanged. `c::run_config(cfg)` with the field
`none` still hands C a null pointer, which is C's to check: the type now says it may be one.

**For the user: a loader's function pointers stay `fn`.** glad declares every OpenGL function
as a global function pointer and a macro naming it, `#define glClear glad_glClear`, null until
`gladLoadGL` fills it. Typed `(fn(…))?`, every OpenGL call in `examples/sdl3` would need an
`or`: `(gl::glClear or return)(gl::GL_COLOR_BUFFER_BIT)`. So a function pointer held in a
global variable or named by a macro is left a plain `fn` (`loader_fn` in
`crates/dz_check/src/lib.rs`), and a call before the loader ran still calls through null.
The choices: keep it so; make it `(fn(…))?` and accept the `or`s; or option 2 of this task
for these alone, a null check that panics at each call through one.

**The audit**, every type an import makes from a C or C++ pointer, and whether C can make it
null behind Dazzle's back:

| From C | To Dazzle | Null? |
|---|---|---|
| a function pointer: field, parameter, result, typedef | `(fn(…))?` | now `none` |
| a function pointer in a global or a macro (a loader's) | `fn(…)` | yes: the case above |
| `T*`, `const T*`: handles, pointer fields, results, parameters | `^mut T`, `^T` | already: read only through `or` or `unsafe` |
| `const char*` | `^cstr` | already: `or` |
| `T&`, `const T&` | `&mut T`, `&T` | no: a null reference is undefined in C++ already |
| a C++ class kept on the heap | a value Dazzle owns | no: Dazzle's own box, made by a constructor |
| `float v[3]`, `std::string_view`, `std::span` parameters | `&[3]f32`, `str`, `&[]T` | no: Dazzle makes them |
| a C++ receiver, `this` | `&self`, `&mut self` | no: a Dazzle reference |

**Decided (the user, 2026-12-05):** option 1, and wider: "shouldn't C function pointers be fn(…)?.. Probably other types too maybe". A C function pointer is imported as `fn(…)?`, so calling one needs `or` or `if let`, and a literal or `let` leaves it `none`. **Part of building it:** go through every type an import makes from a C or C++ pointer (handles, `^cstr`, a class kept on the heap, a reference result, a pointer field or result) and list which C can make null while Dazzle assumes it is not; each such type becomes optional the same way, or the list says why it cannot be null. If one of them would make a common API much worse to use (every raylib or SDL handle optional, say), bring that one back to the user before building it. Spec §15.2 and a §21 row. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** A C function pointer is typed `fn(…)`, which Dazzle code calls
without a check, but a literal or a `let` with no value makes it null, and C may return one:

```c
typedef struct Config { int (*on_tick)(int); const char* name; int value; } Config;  int run_config(Config);
```

```dz
let cfg = c::Config{ value: 3 }
(cfg.on_tick)(3)     // UBSan: call through a null pointer
c::run_config(cfg)   // SEGV inside C
```

**The options.**

1. *A C function pointer is `fn(…)?`*: calling one needs `or` or `if let`. Honest, and every
   callback field read becomes a little longer.
2. *A literal or `let` must name every `fn` field*, and a call through a `fn` read from C
   (a field of a struct C filled, a result) checks for null and panics. Keeps the type; the
   check costs a compare per call through C's pointers.
3. *2 without the panic*: only the literal rule. Leaves C's own nulls.

Recommended: 2.

## Where the code is

| What | Where |
|---|---|
| A C function pointer's type | `crates/dz_check/src/lib.rs`, `foreign_ty`, the `CType::Fn` arm; `loader_fn` for globals and macros |
| Calling one | `crates/dz_check/src/check.rs`, the `NOT_CALLABLE` arm of a call through a value |
| `(fn(…))?` as the C pointer | `crates/dz_c/src/types.rs`, `niche` and `define`; `crates/dz_c/src/lower.rs`, `opt_parts`, `coerce`; `crates/dz_c/src/reflect.rs` |
| The tests | `tests/run/cinterop` (`hooks`, `picked`, `stored`); `crates/dz/tests/run.rs`, `c_interop_hazards_are_refused` |

**Done when** the user has chosen, and each probe above is refused or panics as chosen.
