---
id: T-0720
title: "The bundled TCC cannot build most C examples on Windows: its Windows headers are 2003's"
milestone: M12
status: done
kind: bug
area: build
---

## Done (2026-12-16)

`tools/release.py tcc` lays MinGW-w64 12.0.0's headers (msvcrt flavour) over the TCC it builds
on Windows, with TCC's compiler headers and `tools/tcc/` over them, edits them as below, adds
`tools/tcc/dzcompat.c` to `libtcc1.a`, and writes `.def`s for 21 system DLLs. Every C example
builds through it with no compiler named, and breakout, raylib, the roguelike, RGFW and sokol
start and open their windows (miniaudio, which has none, runs); a C program of `%zu`,
`%lld`, `snprintf` truncation, `strtof`, `atoll`, `strtoull`, `isnan`, `NAN`, `alloca`,
`strcasecmp`, `InterlockedIncrement` and `xinput.h` prints through it what clang's build
prints.

What the user settled, and how it differs from the plan below:

- **The whole header set**, as proposed: "below 200MB is still totally fine".
- **Wine's headers shipped as they are**, not ours (the user: "we can ship Wine's? Then why
  would we write our own?"). Nothing is left out but the `.idl`s and `.tlb`s, which `make
  install` leaves out by default. LGPL 2.1 §5 lets a program use a header's layouts, macros
  and small inline functions, and `dz` already ships TCC under the LGPL; 86 of the headers
  are Wine's. `LICENSE-MinGW-w64.txt` beside `LICENSE-TCC.txt` says which licence covers
  what, and every header `release.py` edits says so on its first line, as the ZPL asks.
- **Fetched from GitHub's mirror by git**, as TCC is: a shallow, sparse fetch of
  `mingw-w64-headers` at the v12.0.0 commit, laid out as its `Makefile.am` installs it, and
  the two files `configure` writes (`_mingw.h`, `sdks/_mingw_ddk.h`) written by
  `install_mingw_headers`. Every edit must match, or the build stops.
- **Two edits the scratch build did not need**, since MSYS2's headers are the UCRT flavour
  and a newer release: `math.h`'s inline `frexpf` and `ldexpf`, under `!defined(_UCRT)`,
  collide with `tcc_libm.h`'s, so TCC skips those two; and `fltwinerror.h` redefines
  `FACILITY_USERMODE_FILTER_MANAGER`, which TCC warns of, so it is under the `#ifndef`
  MinGW-w64's later releases have. `wchar.h` and `swprintf.inl` define no `__mingw_ovr` in
  12.0.0: only `_mingw_mac.h` is edited.
- **Size:** the TCC zipped is 9.2 MB, from 0.75 MB: the Windows release grows by 8.5 MB.
- **The test**, `the_bundled_tcc_builds_every_c_example` in `crates/dz/tests/run.rs`, which
  CI's "Bundled TCC" step runs with the others named `the_bundled_tcc_`: every example
  `beyond_tcc` lets through, built or run by TCC with no compiler named, and breakout,
  raylib, RGFW and sokol among them. Windows only: on Linux the bundled TCC reads the
  system's headers, and whether it builds the windowed examples there is not checked.
- `dz_fetch_builds_the_libraries_a_check_and_a_build_then_reuse` failed wherever a TCC sat
  beside `dz`: it took the note "`tally` is built with CMake, which the TCC … cannot build"
  for CMake running. It looks for `building tally with CMake` now.

## The problem

The bundled TCC (T-0347) is what makes Dazzle self-contained: a debug build with no compiler
named takes it, so a user with no C compiler of their own can build and run the examples.
On Windows it cannot. Found 2026-12-16: `dz build examples/breakout` fails in raylib's GLFW:

```text
…/raylib-…/src/external/glfw/src/win32_platform.h:69: error: include file 'dinput.h' not found
```

TCC's Windows API headers (`lib/tcc/include/winapi`) are a 2005 MinGW-w64 snapshot, Windows
Server 2003's API: no `dinput.h`, `xinput.h`, DirectX, `windowsx.h`, `strings.h`, and
`minwindef.h` and its kin are missing. Of the examples TCC is chosen for, the bundled one
builds ecs, ownership and stb, and nothing else: breakout, raylib and roguelike fail on
`dinput.h`, rgfw and sokol on `windowsx.h`, miniaudio on `strings.h`. (box2d and sdl3 use
CMake and jolt is C++: `beyond_tcc` sends those to the system's compiler, rightly.) With
`DZ_CC` set to cl, clang or gcc every one builds and runs.

TinyCC has nothing newer to offer. Its savannah `winapi-full-for-0.9.27` package is the 2009
snapshot: with shims miniaudio and sokol built, rgfw and raylib did not (`MONITORINFOEX`, a
`HWND` clash); it was dropped.

## The fix, proved on 2026-12-16

**Bundle current MinGW-w64 headers (12.0.0, msvcrt flavour) with TCC, and a small
compatibility layer.** A scratch build did it on Windows 10. Every C example then builds
with that TCC and runs: breakout, raylib, roguelike, rgfw, sokol and miniaudio open their
windows, breakout and the roguelike drawing exactly as clang's builds do, and ecs and
ownership print what they should. A clean build of breakout, raylib with it, took 3.8 s
against clang's 8.4 s, and the roguelike's title screen is up within a second of starting,
as clang's is. `cargo test -p dz --test run` with `DZ_CC` set to that TCC passed every
plain-C program. All ten failures were C++ or CMake programs that `DZ_CC` forced onto TCC
(cppinterop, cppthrow, cpphazards, the cmake/tally fixture, box2d), which `dz` never does
by itself.

The msvcrt flavour because TCC links `msvcrt.dll` (its `lib/msvcrt.def`); the UCRT flavour
would need TCC to link `ucrtbase.dll` and the `api-ms-win-crt-*` sets.

### What it takes

All the files are in full in "The files" below; the build steps are the script at the end.

1. **TCC's own compiler headers stay over MinGW-w64's**: `stdarg.h stddef.h float.h
   stdbool.h stdalign.h stdnoreturn.h stdatomic.h tgmath.h varargs.h tccdefs.h tcclib.h`
   and `tcc/`. Everything else in TCC's `include/` (its old `winapi/` and C library
   headers) goes.
2. **A `_mingw.h` of ours over theirs**, theirs renamed `_mingw_impl.h`. MinGW-w64 decides
   `__int64`, `__MINGW_EXTENSION`, `_CRTIMP` and the rest from `__GNUC__`, so TCC passes as
   GCC 4.2 while `_mingw.h` is read and is TCC again after it, and later headers take their
   plain path rather than GCC's inline assembly and builtins. It also:
   - defines what GCC for MinGW predefines: `__stdcall`, `__fastcall` and `__thiscall`,
     which are empty on x64, and `__unaligned`;
   - takes `printf` and the rest as msvcrt's (`__USE_MINGW_ANSI_STDIO 0`). Windows 10's
     msvcrt prints `%zu` and `%lld`, and MinGW's own versions are in `libmingwex`, which
     TCC doesn't have;
   - makes the headers' inline functions `static __inline__`, since TCC compiles one only
     where it is called; also `__MINGW_INTRIN_INLINE` and printf's overloads
     (`__mingw_ovr`);
   - maps GCC's `__sync` builtins, which the Interlocked intrinsics use, onto TCC's
     `__atomic` ones;
   - makes `__builtin_trap` a `ud2`.
3. **Three small headers of ours**:
   - `vadefs.h`: `va_list` from TCC's `stdarg.h`.
   - `mm_malloc.h`: `_mm_malloc` on `_aligned_malloc`.
   - `dz_tcc_intrin.h`: the x86 intrinsics `winnt.h` uses (`_mm_pause`, the fences,
     `__rdtsc`, `_mm_getcsr`), each as its one instruction.

   `winnt.h` is pointed at `dz_tcc_intrin.h`, and GCC's `x86intrin.h` and `emmintrin.h` are
   **not** shipped: miniaudio turns on its SSE2 code when `__has_include(<emmintrin.h>)` is
   true, and TCC has no SSE types.
4. **Edits to MinGW-w64's headers**, made by the build, not by hand:
   - **`_mingw_impl.h`:** no `__int128` under TCC.
   - **`psdk_inc/intrin-impl.h`:** every intrinsic is inline and its prototype is declared
     `static` first, as its definition is. Otherwise a TCC bug collides at link time:
     after a plain prototype, a static definition and a plain redeclaration (`winbase.h`
     has them, `_InterlockedAnd` among them), TCC defines the function globally in every
     object.
   - **`wchar.h`, `swprintf.inl`, `_mingw_mac.h`:** printf's overloads for a non-GCC
     compiler become `static __inline__` rather than `static`. TCC compiles a plain static
     function whether it is called or not, and with it its calls into `libmingwex`
     (`__ms_vwscanf`).
   - **`math.h`:** its x87 inline assembly is off under TCC (`__CRT__NO_INLINE`). TCC's
     `tcc/tcc_libm.h` is included at the end, with `NAN`, `INFINITY` and `HUGE_VAL*`
     spelled as TCC's own `math.h` spells them, not as `libmingwex`'s variables.
   - **`malloc.h`:** `alloca` and `_alloca` are TCC's `alloca`.
5. **`dzcompat.c`, compiled into `libtcc1.a`**: what the headers ask of MinGW's
   `libmingwex.a`/`libmsvcrt.a` that `msvcrt.dll` does not export:
   - `__acrt_iob_func`;
   - `__isnan`, `__isnanf`, `__isnanl`;
   - `__strtod`;
   - `__ms_vsnprintf`, C99's `vsnprintf` built on `_vsnprintf` and `_vscprintf`;
   - `atoll`, `lldiv`, `strtoll`, `strtoull`, `wcstoll`, `wcstoull`;
   - `strtof`, `strtold`, `wcstof` and the `__mingw_strto*` names.

   `strtof` parses a double and rounds it, which can be one bit off for a decimal halfway
   between two floats.
6. **`.def` files** made by `tcc -impdef` from the building machine's DLLs, beside the
   kernel32 and shell32 ones the release makes today: user32, gdi32, opengl32, winmm,
   ole32, oleaut32, dwmapi, shcore, imm32, comdlg32, advapi32, hid, setupapi, dinput8, dxgi,
   d3d11, version, msvcrt, ws2_32.
7. **Two changes to `dz`**:
   - **`crates/dz_c/src/runtime.rs`**, in the `#if defined(__TINYC__)` block under `#include
     <windows.h>`: put the `typedef`s of `SRWLOCK`, `CONDITION_VARIABLE` and `INIT_ONCE`,
     their `*_INIT` macros and `PINIT_ONCE_FN` under `#ifndef SRWLOCK_INIT`, because the new
     headers have them ("incompatible redefinition of 'SRWLOCK'"). The `dllimport`
     declarations of the functions stay. Fix the block's comment: the headers are no longer
     Windows Server 2003's.
   - **`crates/dz/src/cbuild.rs`**, in the link step, after `link.args(&inputs.flags)`:
     through TCC on Windows (not web), add `-luser32 -lshell32 -ladvapi32`. MinGW's GCC
     links them by itself, and a library written for it takes them as given, as one
     written for MSVC names them in `#pragma comment(lib, …)` under `_MSC_VER` (RGFW). TCC
     imports only what is called, so a program that calls none loads none. Hoist the
     existing `let tcc = …` out of `if gui` for it.

## What to build

- **`tools/release.py tcc`** (`cmd_tcc`), Windows branch:
  - fetch the pinned `mingw-w64-v12.0.0` release (sourceforge or the git tag) and take its
    `mingw-w64-headers` (configure it for the msvcrt CRT, or take `include/` and
    `crt/`, minus what `configure` generates);
  - leave out every LGPL header (below) and every `.idl`;
  - lay it in over TCC as in steps 1 to 4;
  - build `dzcompat.c` into `libtcc1.a` (`tcc -ar x`, add the object, `tcc -ar rcs`);
  - write the `.def`s of step 6.

  Keep the compatibility files in the repository, under `tools/tcc/` (the `_mingw.h`, the
  three headers, `dzcompat.c`, and our own `dinput.h`, `xinput.h`, `rpcsal.h`). Put the
  header edits in `cmd_tcc` as Python, each with its reason as here. The licence of
  MinGW-w64's headers goes beside TCC's, as `cmd_tcc` does for TCC's.
- **Our own `dinput.h`, `xinput.h`, `rpcsal.h`.** 243 of MinGW-w64's headers come from Wine
  and are LGPL (grep `GNU Lesser`); the rest are public domain. The examples read 197
  headers, and three of them are LGPL: `dinput.h` and `xinput.h` (GLFW's joysticks,
  `src/external/glfw/src/win32_platform.h` and `win32_joystick.c`) and `rpcsal.h` (from
  `rpcndr.h`). Write ours of what GLFW uses, and empty SAL macros for `rpcsal.h`, from
  Microsoft's documentation, not Wine's text. Check each one we write by building raylib
  with it and running a gamepad if there is one.
- **The two `dz` changes** of step 7.
- **CI**: the bundled-TCC step (`.github/workflows/ci.yml`, "Bundled TCC") runs only
  `the_bundled_tcc_` tests. Add one that builds every example `beyond_tcc` lets through,
  with no compiler named, and checks the stamp names the bundled TCC, as
  `the_bundled_tcc_builds_every_c_program` does for the run corpus. That way an example
  that stops building through TCC turns CI red.
- **Docs**: `docs/log/` (M12), and the website's pages on the bundled TCC (search
  `../dazzle-lang.github.io/src/content/docs/` for "TCC"), which may say what it cannot
  build.

### How to check it

- `python tools/release.py tcc --target x86_64-windows --out build/tcc`, copy
  `build/tcc/lib/tcc` to `target/lib/tcc`, and then:
  - `cargo test -p dz --test run the_bundled_tcc_`;
  - the new examples test;
  - `dz build` of each example with `DZ_CC` empty.
- Run each: breakout, raylib, roguelike, rgfw and sokol open a window and draw (a
  screenshot against clang's build), miniaudio plays, ecs and ownership print their output.
  Time it on an idle machine: run alongside the test suite, the roguelike took 12 s to
  draw, and on its own under one.
- A C program that uses `printf("%zu")`, `strtof`, `snprintf` truncation, `atoll`,
  `isnan`, `NAN` and `alloca`, through the bundled TCC, against clang's output.
- `the_bundled_tcc_builds_every_c_program` asserts TCC gives no warning on the generated C
  (invariant 7). The headers drew one before the `__builtin_trap` define.
- The whole suite before committing (the runtime changes), and `bench_pins` is not touched:
  TCC is not a bench compiler.
- Size: the bundle is 2.5 MB today. MinGW-w64's `.h` files are about 55 MB, 8 to 9 MB
  compressed. Say in the log what the release archive grew by.

### What to decide first (the user's)

- **The whole header set or a curated one.** The whole set covers any C library, at about
  8 MB more compressed. The 197 headers the examples read are 5.3 MB, but each new
  library may want one more, and a missing header is this bug again. Proposed: the whole
  set, minus the LGPL headers and the `.idl`s.
- **Our own `dinput.h`/`xinput.h`/`rpcsal.h`** rather than shipping Wine's LGPL ones.
  Proposed: our own.

## The files

The scratch build that proved it; paths as `tools/tcc/` would hold them.

`_mingw.h`:

```c
/* MinGW-w64's _mingw.h, read by TCC.
 *
 * MinGW-w64's headers decide their base types and macros (__int64, __MINGW_EXTENSION,
 * _CRTIMP, ...) in _mingw.h from __GNUC__, and expect what GCC for MinGW predefines
 * (__stdcall, __fastcall). TCC passes as GCC 4.2 while _mingw.h itself is read, and is TCC
 * again after it, so every later header takes its plain path rather than GCC's inline
 * assembly and builtins. */
#ifndef _INC__MINGW_H

#if defined(__TINYC__) && !defined(__GNUC__)
#define __GNUC__ 4
#define __GNUC_MINOR__ 2
#define __GNUC_PATCHLEVEL__ 0
#define DZ_TCC_AS_GCC 1
#endif

#ifdef __TINYC__
/* What GCC for MinGW predefines. On x64 there is one calling convention. */
#ifdef _WIN64
#define __stdcall
#define __fastcall
#define __thiscall
#else
#define __stdcall __attribute__((__stdcall__))
#define __fastcall __attribute__((__fastcall__))
#define __thiscall __attribute__((__thiscall__))
#endif
#define __unaligned
/* printf and strtod are msvcrt.dll's, not MinGW's own libmingwex ones, which TCC does not
   have: on Windows 10 msvcrt prints %zu and %lld, and TCC's long double is a double. */
#ifndef __USE_MINGW_ANSI_STDIO
#define __USE_MINGW_ANSI_STDIO 0
#endif
#endif

#include "_mingw_impl.h"

#ifdef DZ_TCC_AS_GCC
#undef __GNUC__
#undef __GNUC_MINOR__
#undef __GNUC_PATCHLEVEL__
#undef DZ_TCC_AS_GCC
/* A function a header defines is the translation unit's own, as TCC's tcc_libm.h needs,
   and the intrinsics psdk_inc/intrin-impl.h defines are too: TCC compiles a static inline
   function only where it is called. So is an overload of printf and the like: GCC's
   __attribute__((__unused__)) before __inline__ makes TCC compile every one, called or not. */
#undef __CRT_INLINE
#define __CRT_INLINE static __inline__
#undef __MINGW_INTRIN_INLINE
#define __MINGW_INTRIN_INLINE static __inline__
#undef __mingw_ovr
#define __mingw_ovr static __inline__ __cdecl
#undef __mingw_static_ovr
#define __mingw_static_ovr __mingw_ovr
/* GCC's __sync builtins, which intrin-impl.h's Interlocked functions are written with, on
   TCC's __atomic ones: each is a full barrier, as __sync's are. */
#define __sync_fetch_and_add(p, v) __atomic_fetch_add((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_sub(p, v) __atomic_fetch_sub((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_and(p, v) __atomic_fetch_and((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_or(p, v) __atomic_fetch_or((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_xor(p, v) __atomic_fetch_xor((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_add_and_fetch(p, v) __atomic_add_fetch((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_sub_and_fetch(p, v) __atomic_sub_fetch((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_lock_test_and_set(p, v) __atomic_exchange_n((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_synchronize() __atomic_thread_fence(5 /* __ATOMIC_SEQ_CST */)
#define __sync_val_compare_and_swap(p, expected, desired) \
    __extension__({ __typeof__(*(p)) dz_expected_ = (expected); \
        __atomic_compare_exchange_n((p), &dz_expected_, (desired), 0, 5, \
            5 /* __ATOMIC_SEQ_CST */); dz_expected_; })
/* GCC's trap, which math.h's fpclassify names in a branch for decimal floats that TCC
   never takes, and warns of everywhere it is used. */
static __inline__ void dz_tcc_trap_(void) { __asm__ __volatile__("ud2"); }
#define __builtin_trap() dz_tcc_trap_()
#endif

#endif
```

(`__ATOMIC_SEQ_CST` is written as 5 because only TCC's `stdatomic.h` defines it.)

`vadefs.h`:

```c
/* va_list as TCC's stdarg.h has it, which MinGW-w64's headers take from here. */
#ifndef _INC_VADEFS
#define _INC_VADEFS
#include <stdarg.h>
#ifndef __GNUC_VA_LIST
#define __GNUC_VA_LIST
typedef va_list __gnuc_va_list;
#endif
#define _VA_LIST_DEFINED
#endif
```

`mm_malloc.h`:

```c
/* _mm_malloc as GCC's own mm_malloc.h has it, on the C library's aligned allocation:
   MinGW-w64's malloc.h asks the compiler for it. */
#ifndef _MM_MALLOC_H_INCLUDED
#define _MM_MALLOC_H_INCLUDED
#include <stddef.h>
void *__cdecl _aligned_malloc(size_t _Size, size_t _Alignment);
void __cdecl _aligned_free(void *_Memory);
static __inline__ void *_mm_malloc(size_t size, size_t align) { return _aligned_malloc(size, align); }
static __inline__ void _mm_free(void *p) { _aligned_free(p); }
#endif
```

`dz_tcc_intrin.h`:

```c
/* The x86 intrinsics MinGW-w64's winnt.h names (YieldProcessor, MemoryBarrier,
   ReadTimeStampCounter, ReadMxCsr...), which GCC's own x86intrin.h gives and TCC has
   none of: each as the one instruction it is. TCC defines no __SSE__, so code that tests
   for SIMD does not reach for the rest. */
#ifndef DZ_TCC_INTRIN_H
#define DZ_TCC_INTRIN_H

#define _MM_HINT_NTA 0
#define _MM_HINT_T0 1
#define _MM_HINT_T1 2
#define _MM_HINT_T2 3

static __inline__ void _mm_pause(void) { __asm__ __volatile__("pause"); }
static __inline__ void _mm_mfence(void) { __asm__ __volatile__("mfence" ::: "memory"); }
static __inline__ void _mm_lfence(void) { __asm__ __volatile__("lfence" ::: "memory"); }
static __inline__ void _mm_sfence(void) { __asm__ __volatile__("sfence" ::: "memory"); }
static __inline__ void _mm_clflush(void const *p) { __asm__ __volatile__("clflush %0" : : "m"(*(char const *)p)); }
static __inline__ void _mm_prefetch(char const *p, int hint) { (void)p; (void)hint; }
static __inline__ void _m_prefetchw(void const *p) { (void)p; }
static __inline__ unsigned long long __rdtsc(void) {
    unsigned lo, hi;
    __asm__ __volatile__("rdtsc" : "=a"(lo), "=d"(hi));
    return ((unsigned long long)hi << 32) | lo;
}
static __inline__ unsigned int _mm_getcsr(void) {
    unsigned int csr;
    __asm__ __volatile__("stmxcsr %0" : "=m"(csr));
    return csr;
}
static __inline__ void _mm_setcsr(unsigned int csr) { __asm__ __volatile__("ldmxcsr %0" : : "m"(csr)); }

#endif
```

`dzcompat.c`:

```c
/* What MinGW-w64's headers ask of the C runtime that msvcrt.dll does not export, and GCC
   finds in MinGW's own libmsvcrt.a. Built by TCC into its libtcc1.a, which every link
   through it takes. */

/* msvcrt's FILE, as MinGW-w64's _iobuf lays it out. */
typedef struct {
    char *_ptr;
    int _cnt;
    char *_base;
    int _flag;
    int _file;
    int _charbuf;
    int _bufsiz;
    char *_tmpfname;
} dz_iobuf;

extern dz_iobuf *__cdecl __iob_func(void);

/* stdin, stdout and stderr, which the headers name as UCRT does. */
void *__cdecl __acrt_iob_func(unsigned index) {
    return &__iob_func()[index];
}

/* isnan, which math.h asks of MinGW's libmingwex. */
int __cdecl __isnan(double x) { return x != x; }
int __cdecl __isnanf(float x) { return x != x; }
int __cdecl __isnanl(long double x) { return x != x; }

/* strtod, which stdlib.h names __strtod for MinGW's C99 one: msvcrt's. */
extern double __cdecl strtod(const char *s, char **end);
double __cdecl __strtod(const char *s, char **end) { return strtod(s, end); }

/* vsnprintf as C99 has it, which stdio.h names __ms_vsnprintf: msvcrt's _vsnprintf,
   which returns -1 and may leave the buffer unterminated when the text is cut short, so
   then the length the whole text needs, as _vscprintf counts it, and a terminator. */
#include <stdarg.h>
typedef unsigned long long dz_size;
extern int __cdecl _vsnprintf(char *d, dz_size n, const char *format, va_list args);
extern int __cdecl _vscprintf(const char *format, va_list args);
int __cdecl __ms_vsnprintf(char *d, dz_size n, const char *format, va_list args) {
    va_list again;
    va_copy(again, args);
    int written = n > 0 ? _vsnprintf(d, n, format, args) : -1;
    if (written < 0 || (dz_size)written >= n) {
        if (n > 0) {
            d[n - 1] = 0;
        }
        written = _vscprintf(format, again);
    }
    va_end(again);
    return written;
}

/* C99's long long and float conversions, which msvcrt.dll has under its own names or
   not at all. A float parsed as a double and rounded again may differ from strtof's in
   the last bit, for a decimal halfway between two floats; TCC's long double is a double. */
extern long long __cdecl _atoi64(const char *s);
extern long long __cdecl _strtoi64(const char *s, char **end, int base);
extern unsigned long long __cdecl _strtoui64(const char *s, char **end, int base);
extern long long __cdecl _wcstoi64(const unsigned short *s, unsigned short **end, int base);
extern unsigned long long __cdecl _wcstoui64(const unsigned short *s, unsigned short **end, int base);
extern double __cdecl wcstod(const unsigned short *s, unsigned short **end);
long long __cdecl atoll(const char *s) { return _atoi64(s); }
typedef struct { long long quot, rem; } dz_lldiv;
dz_lldiv __cdecl lldiv(long long n, long long d) { dz_lldiv r = { n / d, n % d }; return r; }
long long __cdecl strtoll(const char *s, char **end, int base) { return _strtoi64(s, end, base); }
unsigned long long __cdecl strtoull(const char *s, char **end, int base) { return _strtoui64(s, end, base); }
long long __cdecl wcstoll(const unsigned short *s, unsigned short **end, int base) { return _wcstoi64(s, end, base); }
unsigned long long __cdecl wcstoull(const unsigned short *s, unsigned short **end, int base) { return _wcstoui64(s, end, base); }
float __cdecl strtof(const char *s, char **end) { return (float)strtod(s, end); }
long double __cdecl strtold(const char *s, char **end) { return strtod(s, end); }
float __cdecl wcstof(const unsigned short *s, unsigned short **end) { return (float)wcstod(s, end); }
double __cdecl __mingw_strtod(const char *s, char **end) { return strtod(s, end); }
float __cdecl __mingw_strtof(const char *s, char **end) { return (float)strtod(s, end); }
long double __cdecl __mingw_strtold(const char *s, char **end) { return strtod(s, end); }
float __cdecl __mingw_wcstof(const unsigned short *s, unsigned short **end) { return (float)wcstod(s, end); }
```

The scratch build script, in Git Bash: `B` is the TCC `release.py tcc` builds today, `T`
the new one, `C` the folder holding the files above. It took MSYS2's
`/c/msys64/mingw64/include`, which mixes in other packages' headers (Python, OpenSSL, Tcl,
X11, C++): the release takes MinGW-w64's own release instead.

```sh
I=$T/include
rm -rf $T && mkdir -p $T && cp $B/tcc.exe $B/libtcc.dll $T/ && cp -r $B/lib $T/lib
mkdir -p $I && cp -r /c/msys64/mingw64/include/. $I/
# What only the compiler can say: TCC's own.
for h in stdarg.h stddef.h float.h stdbool.h stdalign.h stdnoreturn.h stdatomic.h tgmath.h varargs.h tccdefs.h tcclib.h; do
  cp $B/include/$h $I/$h
done
cp -r $B/include/tcc $I/tcc
mv $I/_mingw.h $I/_mingw_impl.h
cp $C/*.h $I/
# TCC has no 128-bit integer, and warns of the mode that would make one.
sed -i "s/^#ifndef __SIZEOF_INT128__$/#if !defined(__SIZEOF_INT128__) \&\& !defined(__TINYC__)/" $I/_mingw_impl.h
# winnt.h's intrinsics from our header, not GCC's x86intrin.h and emmintrin.h, whose
# presence tells libraries such as miniaudio that SSE2 is there. (Ship neither of GCC's.)
sed -i -E 's/^(# *include) <(x86intrin|emmintrin)\.h>/\1 <dz_tcc_intrin.h>/' $I/winnt.h
# An intrinsic is always the translation unit's own: TCC has no library of them.
sed -i -E 's/^#define __INTRINSICS_USEINLINE$/#define __INTRINSICS_USEINLINE __MINGW_INTRIN_INLINE/' $I/psdk_inc/intrin-impl.h
# Each intrinsic's prototype static as its definition is (the TCC linkage bug above).
awk '{ if (prolog && $0 !~ /^#/) { $0 = "__INTRINSICS_USEINLINE " $0 } prolog = ($0 ~ /^#if __INTRINSIC_PROLOG\(/); print }' $I/psdk_inc/intrin-impl.h > $I/psdk_inc/intrin-impl.h.new && mv $I/psdk_inc/intrin-impl.h.new $I/psdk_inc/intrin-impl.h
# printf's and scanf's overloads inline, as they are for GCC.
sed -i 's/^#define __mingw_ovr static __cdecl$/#define __mingw_ovr static __inline__ __cdecl/' $I/wchar.h $I/swprintf.inl $I/_mingw_mac.h
# math.h's inline functions are x87 assembly TCC cannot take; tcc_libm.h has its own.
sed -i "s/^#ifndef __CRT__NO_INLINE$/#if !defined(__CRT__NO_INLINE) \&\& !defined(__TINYC__)/" $I/math.h
# alloca as TCC builds it in, not a function: malloc.h names it so for GCC alone.
sed -i "s/^#ifdef __GNUC__$/#if defined(__GNUC__) || defined(__TINYC__)/" $I/malloc.h && sed -i "s/__builtin_alloca((x))/alloca((x))/" $I/malloc.h
# The C99 functions msvcrt.dll does not have, as TCC's own math.h gives them, and C99's
# constants as TCC's own math.h spells them, not as libmingwex's variables.
printf '\n#ifdef __TINYC__\n#include "tcc/tcc_libm.h"\n#undef NAN\n#undef HUGE_VALF\n#undef HUGE_VALL\n#undef INFINITY\n#define NAN (0.0F/0.0F)\n#define HUGE_VALF (1.0F/0.0F)\n#define HUGE_VALL (1.0L/0.0L)\n#define INFINITY (1.0F/0.0F)\n#endif\n' >> $I/math.h
# Every system DLL these libraries link, from this Windows' own.
for dll in kernel32 user32 gdi32 shell32 opengl32 winmm ole32 oleaut32 dwmapi shcore imm32 comdlg32 advapi32 hid setupapi dinput8 dxgi d3d11 version msvcrt ws2_32; do
  (cd $T/lib && ../tcc.exe -impdef "C:\\Windows\\System32\\$dll.dll" -o $dll.def)
done
# libtcc1.a again, with what the headers ask of the C runtime and msvcrt.dll lacks.
mkdir -p ar-x && (cd ar-x && $T/tcc.exe -ar x $T/lib/libtcc1.a && $T/tcc.exe -c $C/dzcompat.c -o dzcompat.o && rm $T/lib/libtcc1.a && $T/tcc.exe -ar rcs $T/lib/libtcc1.a *.o)
```

## Where the code is

| What | Where |
|---|---|
| Which libraries TCC cannot build | `crates/dz/src/cbuild.rs` (`beyond_tcc`, `c_compiler`) |
| What a link through TCC adds | `crates/dz/src/cbuild.rs` (the link step, `if gui`, after `inputs.flags`) |
| The runtime's own Windows declarations for TCC | `crates/dz_c/src/runtime.rs` (`#if defined(__TINYC__)` under `#include <windows.h>`) |
| What the bundle holds, and the pinned TCC | `tools/release.py` (`cmd_tcc`, `TCC_COMMIT`) |
| MinGW-w64's headers: the pin, the layout, the edits | `tools/release.py` (`MINGW_COMMIT`, `install_mingw_headers`, `tcc_headers`) |
| The compatibility layer and `dzcompat.c` | `tools/tcc/` |
| The examples through TCC | `crates/dz/tests/run.rs` (`the_bundled_tcc_builds_every_c_example`) |
| CI's bundled-TCC step | `.github/workflows/ci.yml` ("Bundled TCC") |
| The bundled-TCC tests | `crates/dz/tests/run.rs` (`the_bundled_tcc_builds_every_c_program`) |
| Where `dz` finds the bundle | `crates/dz/src/toolchain.rs` (`bundled_tcc`) |
