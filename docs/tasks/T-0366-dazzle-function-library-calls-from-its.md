---
id: T-0366
title: A Dazzle function a library calls from its own thread is not checked
milestone: M19
status: done
kind: design
area: concurrency
---

**Done 2026-12-07** (r226). A C function pointer is `(fn(…))?`, a plain `fn` (T-0381 made
it optional), so a `#[main_thread]` function handed to C is refused (`DZ0594`). The recipe
key is `same_thread`: `same_thread = ["hz::call_twice", "sapp_desc.frame_userdata_cb"]`
names a function taking callbacks, as `keeps` names one, or a field holding one as
`Type.field`; those are `#[main_thread] fn`. A function pointer in a global or a macro (a
loader's) stays `#[main_thread] fn`, as Dazzle calls it and never hands it over. The
refusals are in `crates/dz/tests/run.rs` (`c_interop_hazards_are_refused`), not in
`tests/errors/`, whose single-file programs cannot import a header; the accepted case is
`same thread` in `tests/run/cinterop`. Examples given the line: `sokol`, `box2d`, `sdl3`.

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
| A C function pointer's type, `MainThread(false)` | `crates/dz_check/src/lib.rs`, `foreign_ty`, the `CType::Fn` arm |
| What `same_thread` makes `#[main_thread] fn` | `crates/dz_check/src/lib.rs`, `same_thread_fn`, used in `foreign_params`, `foreign_method_sig`, a struct's fields in `collect_foreign`, and `loader_fn` |
| The refusal | `crates/dz_check/src/check.rs`, the `MAIN_THREAD_FN_VALUE` arm of a type mismatch |
| The recipe key, read and checked | `crates/dz_project/src/lib.rs`, `same_thread`, `unknown_callbacks`, `Trust::same_thread` |
| The tests | `crates/dz/tests/run.rs`, `c_interop_hazards_are_refused`, `a_recipe_same_thread_names_what_the_header_declares`; `tests/run/cinterop` |

**Done when** the user has chosen, and a callback that runs elsewhere cannot be a
`#[main_thread]` function, with a test in `tests/errors/` and the accepted case in
`tests/run`.
