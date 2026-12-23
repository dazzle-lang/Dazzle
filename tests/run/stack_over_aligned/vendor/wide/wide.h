#pragma once
#include <stdbool.h>
#include <stdint.h>

/* Aligned past the 16 bytes a stack keeps, as AVX vectors and a cache line are. */
typedef struct Wide32 {
    _Alignas(32) float x[8];
} Wide32;

typedef struct Wide64 {
    _Alignas(64) int n;
} Wide64;

static inline bool at_32(const Wide32* w) { return (uintptr_t)w % 32 == 0; }
static inline bool at_64(const Wide64* w) { return (uintptr_t)w % 64 == 0; }
