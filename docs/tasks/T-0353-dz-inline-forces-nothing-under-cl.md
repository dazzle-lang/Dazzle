---
id: T-0353
title: DZ_INLINE forces nothing under cl.exe: MSVC never defines __OPTIMIZE__
milestone: M21
status: done
kind: bug
area: codegen
---

**What is wrong.** Spec §12.8 says `#[inline]` inlines every call in an optimised build
(D-0107, r137). The C runtime spells that `DZ_INLINE`, and picks `__forceinline` under MSVC
only when `__OPTIMIZE__` is defined:

```c
#if defined(__OPTIMIZE__) && (defined(__GNUC__) || defined(__clang__))
#define DZ_INLINE inline __attribute__((always_inline))
#elif defined(__OPTIMIZE__) && defined(_MSC_VER)
#define DZ_INLINE __forceinline
#else
#define DZ_INLINE inline
#endif
```

GCC and clang define `__OPTIMIZE__` at `-O1` and above. `cl.exe` never defines it, at `/O2`
or anywhere else, so under MSVC `#[inline]` is only a hint in every build. This was found
reading the code on Linux while deleting the C++ backend (T-0342), and was not checked on
Windows.

**The fix.** `cbuild.rs` already knows the build's `Optimize` when it sets the flags. Under
MSVC, for `Release` and `Shipping`, pass a define of `dz`'s own (`/DDZ_OPTIMIZE`), and test
`defined(DZ_OPTIMIZE)` in that branch of `DZ_INLINE` instead of `__OPTIMIZE__`. Keep the
GNU branch on `__OPTIMIZE__`, which a user's `DZ_CFLAGS=-O2` on a debug build also sets.

**Done when** `run.rs`'s `inline_forces_every_call_in_an_optimised_build`, which checks that
the C is written `static DZ_INLINE` and runs it through clang and gcc, also runs through `cl`
when `DZ_CC=cl` (CI's msvc row). It should check from the object or a listing that `twice`
was inlined at `/O2`, and that `fact`, which calls itself, was not forced. That last case
matters because MSVC warns (C4714) when `__forceinline` cannot be honoured, and the msvc
row builds with `/WX`.

**Where the code is**

| What | Where |
|---|---|
| `DZ_INLINE` | `crates/dz_c/src/runtime.rs`, the `/* A body written #[inline] … */` block |
| Which functions are written `DZ_INLINE` | `crates/dz_c/src/lib.rs`, `copied_body` and its callers |
| The MSVC flags of the C build | `crates/dz/src/cbuild.rs`, `build` (the `if msvc` branch) |
| The test | `crates/dz/tests/run.rs`, `inline_forces_every_call_in_an_optimised_build` |

**Done (2026-12-05).** The fix described above: `/DDZ_OPTIMIZE` in an optimised MSVC build,
tested in `DZ_INLINE`, and C4714 off. The test's `cl` branch runs on CI's msvc row.
`docs/log/m21-msvc.md` has the entry.
