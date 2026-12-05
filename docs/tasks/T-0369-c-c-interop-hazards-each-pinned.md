---
id: T-0369
title: C and C++ interop hazards, each pinned to an outcome under the sanitizers
milestone: M7b
status: open
kind: feature
area: interop
---

**Why (the user's call, 2026-12-05).** Spec §1.1 promises safe code reaches no undefined
behaviour, and the boundary with C and C++ is where that promise is weakest: `tests/run`
holds what works, not what was tried and refused. T-0367 showed it, fixing a literal that
left out a C++ vtable and finding the same crash a second way at once (T-0368). The user
asked for every such check "and probably more too".

**What to build.** A matrix of hazards at the boundary, one row each, every row pinned to
one outcome:

1. *refused at compile time*, with its diagnostic code;
2. *defined at run time*, a panic or the right value, run under ASan and UBSan with memory
   never reused (T-0370);
3. *vouched for by the recipe* (`keeps`, `thread_safe`, T-0366's callbacks): what Dazzle
   cannot check, said in §15, with the row showing the recipe's promise kept.

A probe that lands in none of them is a hole: a `kind: bug` task of its own, with the probe
as its test.

**The C++ side under the sanitizers too.** `DZ_CFLAGS` reaches Dazzle's code, not a
vendored library's, so a bad write inside C++ is not seen today (`docs/testing.md`,
"Checking under the sanitizers"). The fixtures this task adds, and `tests/run/cppinterop`,
are built with the sanitizer flags on their C and C++ sources as well, and the wrappers.

**Hazards to probe, at least.**

- *Aliasing at a call*: `&mut x` and `&x` to one C++ function (`T&`, `const T&`); a view of a
  C++ object's field held across a non-`const` method on it; a reference a method returns
  into the object, held across another call; a `&mut` lent to C++ that a callback reaches
  again through its `state` pointer.
- *Building and ending*: a literal (DZ0710, T-0367); `let x: T` with no value (T-0368); a copy
  or move of a class whose copy or move constructor does work, in a `let`, a `List`, a
  return; its destructor run once, after a move, in a `List` that grows, on a panic path;
  an abstract class's constructor; a class with a deleted copy.
- *What C++ keeps*: a pointer kept past the call without `keeps` (refused or `unsafe`); an
  object freed while the library holds it (Jolt's listener dropped before the system); a
  `std::string*` handle used after what owns it is gone.
- *Values Dazzle trusts*: an enum value outside its variants, then `match`ed; a `bool` that
  is neither 0 nor 1; a null where the type is not optional; a `const char*` that does not
  outlive the call; text that is not UTF-8; a size that does not fit `usize` or `i32`.
- *Callbacks*: the thread one runs on (T-0366); one that panics, or that a C++ exception
  passes through (D-0149); one called again while it runs.
- *Exceptions*: thrown by a constructor, a destructor, an operator, a callback's caller.

## Where the code is

| What | Where |
|---|---|
| The tests that run programs, and the sanitizer job's two | `crates/dz/tests/run.rs`, `every_program_is_clean_under_sanitizers` |
| Flags for Dazzle's code, not a library's | `DZ_CFLAGS` in `crates/dz/src/toolchain.rs`; a source recipe's build in `crates/dz/src/native.rs` |
| The C++ fixture to extend | `tests/run/cppinterop`, `tests/run/cppthrow` |
| A matrix to model the corpus on | `crates/dz_driver/tests/feature_matrix/` |

**Done when** every hazard above has a row and an outcome, the C++ side is built under the
sanitizers in CI's `sanitizers` job, and every hole found is a bug task with its probe.
