---
id: T-0381
title: A C function pointer is a non-optional fn, yet zero by default
milestone: M7b
status: open
kind: bug
area: interop
---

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
| A C function pointer's type | `crates/dz_check/src/lib.rs`, `foreign_ty`, the `CType::Fn` arm |
| A literal's defaults | `crates/dz_check/src/check.rs`, `struct_literal` |

**Done when** the user has chosen, and each probe above is refused or panics as chosen.
