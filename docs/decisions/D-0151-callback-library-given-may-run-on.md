---
id: D-0151
title: A callback a library is given may run on any thread
status: decided
---

**Decided, 2026-12-05, by the user: spec §15.1, §22.5.** To be built in
[T-0366](../tasks/T-0366-dazzle-function-library-calls-from-its.md).

**The question.** A Dazzle function handed to C or C++ as a callback may be called on a
thread the library owns: miniaudio's data callback runs on its audio thread, and a Jolt
contact listener on Jolt's job threads. §22.5 keeps `#[main_thread]` code, and the statics it
touches, on the main thread, but a C function pointer was typed `#[main_thread] fn`, so any
function fitted it, a `#[main_thread]` one included, and the library then called it from
wherever it liked. A `fill` that read a `#[main_thread]` static, or called raylib, compiled
and raced.

**The options.** (1) The recipe lists the callbacks that run elsewhere; (2) every callback is
taken to run anywhere, unless the recipe says the library calls it back on the thread that
called the library; (3) leave it, and say a callback is the program's to keep thread-safe.

**Decided: option 2, named per callback.** A C function pointer is a plain `fn(…)`, which a
`#[main_thread]` function is not (§22.5), so handing one to a library is refused where it is
handed over, as `spawn` refuses one. A recipe names the callbacks its library calls back
only on the calling thread, during the call, as GLFW's input callbacks run inside
`glfwPollEvents` and raylib's log callback inside the raylib call; those stay
`#[main_thread] fn`. It names them one by one, the function that takes the callback or the
field that holds it, because one library may have both kinds: SDL's event watchers may run
on another thread, its other callbacks do not.

**Why.** The C signature does not say, and whether a library is thread-safe says nothing of
where it calls back: miniaudio's device is made on the main thread and calls back on its
own. Wrong this way, a program is refused and the recipe gains a line; wrong the other way,
it races and compiles. It is the rule §22 already has for a function value handed to code
Dazzle cannot see, and the recipe vouches for what it knows as it does with `keeps` and
`thread_safe`.

**What it does not cover.** The `void*` state a callback is handed back is cast in `unsafe`,
so what it shares with the main thread is the program's to keep safe, as any `unsafe` cast
is.

**What it changes.** §15.1 gains the recipe's list and §22.5 says a C function pointer is a
plain `fn`. `examples/miniaudio`'s `fill` and the Jolt example's `touched` already fit; an
example whose GLFW or raylib callback calls the library needs the recipe line.
