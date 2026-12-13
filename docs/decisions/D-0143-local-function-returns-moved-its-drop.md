---
id: D-0143
title: A local a function returns is moved, and its drop runs at its defaults
status: decided
revised: r269 (T-0618)
---

**Reversed since, by r269 (T-0618, the user's call, 2026-12-13):** a returned local is handed
to the caller and not dropped, which was option 2. What ruled it out, that C++17 could not
promise it for every shape, went with the C++ backend: the C is the compiler's own, so a
returned local is never dropped on any compiler. The rest is the decision as it was made;
the spec is what the language is now.

**Decided, 2026-12-01, by the user: spec §6.4, §6.5, r184.** The question left open by
[T-0260](../tasks/T-0260-program-drops-depend-on-whether-c.md), met building with MSVC.

**The question.** `fn made() -> Loud { let l = Loud{ id: 1 }; return l }`, for a type with a
`drop` and an `impl Clone`, was emitted as `return l;`. C++17 lets a compiler build the
result in `l`'s place (NRVO) or move `l` into it; it does not say which. With NRVO, `l` is the
result and its `drop` never runs; without it, `l` is moved from, reset, and its `drop` runs at
its defaults. clang++ and g++ applied it where a function returns one local and not where it
returns one of two (`if c { return a } return b`); `cl.exe` only at `/O2` or with
`/Zc:nrvo`. A `drop` that prints, counts or frees showed the difference, so the output of a
program depended on the compiler and on the shape of the function. A type with a `drop` and
no `impl Clone` was already always moved, `return ::dz::rt::mv(l)`.

**The options put.**

1. A returned local is always moved, and its `drop` runs at its defaults.
2. A returned local is the result, and its `drop` never runs. C++17 cannot promise this for
   every shape, so returns would need another lowering, and §6.5 an exception.
3. §6.5 stops promising whether a moved-from value's `drop` runs.

**The user chose 1.** It is what §6.4 and §6.5 already said: a value is moved when it is
returned, and `drop` runs on a moved-from value, harmlessly, as after `let b = a`. Now the
generated C++ does so on every compiler and in every shape: a returned local that is not
plain data is `return ::dz::rt::mv(l)`. Plain data has no `drop` and copies as it moves, so
nothing can tell, and it is left to the compiler. The cost is a move, a few stores to reset
the local, and its `drop` on the reset value, where a compiler would have elided all three.

Tested by `drops_do_not_depend_on_copy_elision` in `crates/dz/tests/run.rs`, which builds a
program with elision on and off on any compiler (`-fno-elide-constructors`, `/Zc:nrvo-`).
