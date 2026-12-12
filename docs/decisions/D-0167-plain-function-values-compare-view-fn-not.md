---
id: D-0167
title: Two plain function values compare with == and !=; a view fn does not
status: decided
---

**Decided by the user, 2026-12-12 (T-0612), r261: spec §5.4.**

**The question.** `f == g` on two function values was accepted by the checker and refused by
the C backend, and the spec said nothing. The choice was to refuse it, or to compare the two
C function pointers.

**The resolution.** The user asked why function pointers should not compare, at least to
know whether one is null; Claude had suggested refusing.

- **Two plain `fn` values compare with `==` and `!=`**, equal when they name the same
  function: in C, two function pointers. It is cheap and well defined.
- **A function value is never null.** One that may be absent is `(fn(…) -> T)?`, compared
  with `none`, which was already so; it is one pointer in C, null when absent.
- **Two functions of identical code may compare equal** where the linker folds them, as
  MSVC's `/OPT:ICF` does in an optimised build. Rust warns on function pointer comparison
  for this reason (`unpredictable_function_pointer_comparisons`, since 1.85); the spec says
  it instead.
- **A `view fn` is not compared (`DZ0922`):** it may hold a closure, its code and what it
  captured, so two have no one answer.
- **Functions have no order**: `<` on them is `DZ0514`.

Spec: §5.4.
