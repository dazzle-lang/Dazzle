/* MinGW-w64's _mingw.h, read by TCC (T-0720). Dazzle's own, laid over MinGW-w64's by
 * `tools/release.py tcc`, which renames theirs _mingw_impl.h.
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
   TCC's __atomic ones: each is a full barrier, as __sync's are. __ATOMIC_SEQ_CST is written
   as 5 because only TCC's stdatomic.h defines it. */
#define __sync_fetch_and_add(p, v) __atomic_fetch_add((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_sub(p, v) __atomic_fetch_sub((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_and(p, v) __atomic_fetch_and((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_or(p, v) __atomic_fetch_or((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_fetch_and_xor(p, v) __atomic_fetch_xor((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_add_and_fetch(p, v) __atomic_add_fetch((p), (v), 5 /* __ATOMIC_SEQ_CST */)
#define __sync_sub_and_fetch(p, v) __atomic_sub_fetch((p), (v), 5 /* __ATOMIC_SEQ_CST */)
/* The two below have no form of TCC's that takes the value itself, `_n`: one names a function that
   no library has (T-1661). */
#define __sync_lock_test_and_set(p, v) \
    __extension__({ __typeof__(*(p)) dz_new_ = (v), dz_old_; \
        __atomic_exchange((p), &dz_new_, &dz_old_, 5 /* __ATOMIC_SEQ_CST */); dz_old_; })
#define __sync_synchronize() __atomic_thread_fence(5 /* __ATOMIC_SEQ_CST */)
#define __sync_val_compare_and_swap(p, expected, desired) \
    __extension__({ __typeof__(*(p)) dz_expected_ = (expected), dz_desired_ = (desired); \
        __atomic_compare_exchange((p), &dz_expected_, &dz_desired_, 0, 5, \
            5 /* __ATOMIC_SEQ_CST */); dz_expected_; })
/* GCC's trap, which math.h's fpclassify names in a branch for decimal floats that TCC
   never takes, and warns of everywhere it is used. */
static __inline__ void dz_tcc_trap_(void) { __asm__ __volatile__("ud2"); }
#define __builtin_trap() dz_tcc_trap_()
#endif

#endif
