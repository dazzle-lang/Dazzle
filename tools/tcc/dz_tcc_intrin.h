/* The x86 intrinsics MinGW-w64's winnt.h names (YieldProcessor, MemoryBarrier,
   ReadTimeStampCounter, ReadMxCsr...), which GCC's own x86intrin.h gives and TCC has
   none of: each as the one instruction it is (T-0720). `tools/release.py tcc` points
   winnt.h here in place of x86intrin.h and emmintrin.h, which are not shipped: miniaudio
   turns its SSE2 code on when `__has_include(<emmintrin.h>)` is true, and TCC has no SSE
   types. TCC defines no __SSE__, so code that tests for SIMD does not reach for the rest. */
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
