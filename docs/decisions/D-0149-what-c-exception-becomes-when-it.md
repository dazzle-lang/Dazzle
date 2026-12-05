---
id: D-0149
title: What a C++ exception becomes when it reaches Dazzle
status: decided
---

**Decided, 2026-12-05, by the user: spec §15.6, r201.** Built in
[T-0355](../tasks/T-0355-what-c-exception-becomes-when-it.md).

**The question.** A C++ function called through its wrapper may throw. Nothing caught the
exception, so it reached the wrapper's `extern "C"` boundary and C++ called
`std::terminate`: the program ended with libstdc++'s "terminate called after throwing…",
not a Dazzle panic, and with no location.

**The options.**

1. *The wrapper catches it and Dazzle panics*, naming the C++ function and the exception's
   `what()`, at the Dazzle call.
2. *The exception is an error the program handles*: a function not `noexcept` is fallible,
   `T!` (§9), and its call needs `try` or `!`. Nearly every C++ function is not `noexcept`,
   so every call into ImGui or Jolt would grow one, for exceptions those libraries never
   throw.
3. *Leave it*: an exception that escapes ends the program, as in C++ with nothing catching
   it.

**Decided: option 1.** An exception that reaches a wrapper is a panic:

```text
panic: C++ exception from `thrower::Gauge::read`: over the limit
  at src/main.dz:12:25
```

One that is not a `std::exception` says so, having no `what()`. The location is the Dazzle
call's, which every wrapper is passed. The panic is any panic's: the same exit, the same in
a test.

**Why.** A mistake a program cannot handle is a panic (§1.1), and an exception escaping a
library is one: Dazzle has no unwinding for it to continue through. It costs nothing where
nothing throws, under the table-based exception models every target uses. Option 2 can be
added later for one function at a time, named in a recipe, if a library uses exceptions for
errors a program should handle.

**What it changes.** §15.6 says what an exception becomes. The wrapper puts the call in a
`try`, left out where the compiler has exceptions off. MSVC compiles C++ with `/EHsc`, as
CMake does, without which it unwinds nothing.
