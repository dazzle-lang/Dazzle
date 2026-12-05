---
id: T-0355
title: What a C++ exception becomes when it reaches a wrapper
milestone: M7b
status: done
kind: design
area: interop
where: `crates/dz_c/src/wrap.rs` (`callable`); the runtime's panic, `crates/dz_c/src/runtime.rs`
---

**Done, 2026-12-05 (D-0149, r201): option 1.** A wrapper puts its call in a `try`, under
`__cpp_exceptions` or `_CPPUNWIND`, and its `catch` calls the runtime's `dz_panic_cpp` with
the C++ function's name, `what()` or nothing, and the Dazzle call's location, which every
wrapper now takes as its last parameter. MSVC compiles C++ with `/EHsc`. Wrappers are
compiled with the project's defines and include dirs, never a recipe's `flags`, so a
library built with `-fno-exceptions` still has wrappers with exceptions on, which is
harmless. Tested by `tests/run/cppthrow`, and by
`a_cpp_exception_that_is_not_a_std_exception_is_a_panic` in `crates/dz/tests/run.rs`.


**The question, for the user.** A C++ function called through its wrapper may throw. Today
nothing catches the exception, so it reaches the `extern "C"` wrapper's boundary, and C++
calls `std::terminate`. The probe of 2026-12-05 had this function:

```cpp
int may_throw(int x) { if (x < 0) throw std::runtime_error("negative"); return x; }
```

Calling it from Dazzle with `-1` prints libstdc++'s "terminate called after throwing an
instance of 'std::runtime_error' what(): negative" and aborts. The program gets no
Dazzle panic and no location. Spec §15 says nothing about exceptions.

**The options.**

1. **The wrapper catches the exception and panics** (recommended). Every wrapper's call is
   put in `try { … } catch (const std::exception& e) { … } catch (...) { … }`, and the
   catch calls the runtime's panic with `e.what()` and the Dazzle call's location. A Dazzle
   program then sees what it sees for any other bug: "panic at src/main.dz:12: C++
   exception: negative", and the same exit status, panic hook and `#[test]` behaviour. Cost:
   nothing on the path that does not throw under the zero-cost exception models (Itanium,
   x64 SEH), and a slightly larger wrapper object. The location means the wrapper takes the
   Dazzle call's `dz_SourceLocation*`, which it has no parameter for today. The other way
   is to panic with the wrapper's own name and no location, and let the C output's
   backtrace show the caller.
2. **The exception becomes an error the program handles.** A function not marked
   `noexcept` would be fallible (`T!`, spec §9), and its call would need `try` or `!`.
   Exact, but nearly every C++ function is not `noexcept`. So every call into ImGui or
   Jolt would grow a `!`, for exceptions those libraries never throw (ImGui and Jolt build
   with exceptions off).
3. **Leave it, and document it**: an exception escaping a C++ library ends the program, as
   it does in C++ with nothing catching it. No work, and no message in Dazzle's form.

Option 1 matches spec §1.1: a mistake the program cannot handle is a panic. It costs a
program that never throws nothing. Option 2 could later be added for one function, through
the recipe (`fallible = ["Importer::load"]`), if a library uses exceptions for errors.

## Where the code is

| What | Where |
|---|---|
| A wrapper's text | `crates/dz_c/src/wrap.rs`, `Gen::callable` (the call it writes) and `prelude` |
| How a wrapper is compiled | `crates/dz/src/wrap.rs`; the flags come from the recipe and the build |
| The runtime's panic | `crates/dz_c/src/runtime.rs`, `dz_panic` |

**Done when** the user has chosen. For option 1:
- `tests/run/cppinterop` calls a function that throws, in a program whose expected output
  is a panic naming the exception's `what()`. Its exit status is a panic's.
- A function that does not throw runs as before.
- A wrapper whose header is compiled with exceptions off (`-fno-exceptions`) still compiles:
  its `try` must be left out under `__cpp_exceptions` being undefined.
