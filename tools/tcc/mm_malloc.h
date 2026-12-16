/* _mm_malloc as GCC's own mm_malloc.h has it, on the C library's aligned allocation:
   MinGW-w64's malloc.h asks the compiler for it, and TCC has none (T-0720). */
#ifndef _MM_MALLOC_H_INCLUDED
#define _MM_MALLOC_H_INCLUDED
#include <stddef.h>
void *__cdecl _aligned_malloc(size_t _Size, size_t _Alignment);
void __cdecl _aligned_free(void *_Memory);
static __inline__ void *_mm_malloc(size_t size, size_t align) { return _aligned_malloc(size, align); }
static __inline__ void _mm_free(void *p) { _aligned_free(p); }
#endif
