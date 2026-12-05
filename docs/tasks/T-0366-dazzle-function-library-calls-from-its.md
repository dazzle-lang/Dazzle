---
id: T-0366
title: A Dazzle function a library calls from its own thread is not checked
milestone: M19
status: open
kind: design
area: concurrency
---

**Decided, 2026-12-05 (D-0151): option 2, named per callback.** A C function pointer is a
plain `fn(…)`, so a `#[main_thread]` function handed to a library is refused; a recipe
names, one by one, the callbacks its library calls only on the calling thread (the function
that takes one, or the field that holds it), which stay `#[main_thread] fn`. To build: the
recipe key (its spelling is part of building it, beside `keeps` and `thread_safe`), the
type, a `tests/errors` case, the accepted case in `tests/run`, and the examples whose
callbacks call their library given the recipe line.

**The question, for the user.** A Dazzle function handed to C or C++ as a callback may be
called on a thread the library owns: miniaudio's data callback runs on its audio thread,
and a Jolt contact listener runs on Jolt's job threads when its job system has any. Spec
§22.5 keeps `#[main_thread]` code, and the statics it touches, on the main thread. A
callback is outside that check: `foreign_ty` types a C function pointer as `main_thread`
(it is "called from Dazzle"), so any function fits it, a `#[main_thread]` one included, and
the library then calls it from wherever it likes. Found 2026-12-05 while settling D-0148,
whose forwarders hand Dazzle functions to C++ the same way.

`examples/miniaudio` is correct today only because `fill` touches nothing but the `Synth`
it is handed. A `fill` that read a `#[main_thread]` static, or called raylib, would compile
and race.

**Options.**

1. *The recipe says which callbacks run elsewhere*, as `thread_safe` says which functions
   may be called from anywhere: `callbacks_on_threads = ["ma_device_config.dataCallback",
   "JPH::ContactListener"]`. A function stored there must not be `#[main_thread]`, nor
   reach a main-thread static, and what it is handed must be `Share`.
2. *Every callback is assumed to run anywhere*, unless the recipe says the library calls
   back only on the thread that called it. Safe by default; most of raylib's and GLFW's
   callbacks are on the main thread, so those recipes would say so.
3. *Leave it*, and say in §15.2 that a callback is the program's to keep thread safe.

Recommended: 2. A callback is a function value handed to code Dazzle cannot see, which is
what §22 already treats as reaching any thread, and the recipe already vouches for what it
knows with `keeps` and `thread_safe`.

## Where the code is

| What | Where |
|---|---|
| A C function pointer's type, `main_thread: true` | `crates/dz_check/src/lib.rs`, `foreign_ty`, the `CType::Fn` arm |
| What a recipe vouches for | `crates/dz_project/src/lib.rs`, `keeps` and `thread_safe` |
| Where a function runs | `crates/dz_check/src/threads.rs` |

**Done when** the user has chosen, and a callback that runs elsewhere cannot be a
`#[main_thread]` function, with a test in `tests/errors/` and the accepted case in
`tests/run`.
