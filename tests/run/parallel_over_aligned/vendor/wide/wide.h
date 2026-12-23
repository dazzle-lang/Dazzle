#pragma once

/* Aligned past the 16 bytes a heap keeps, as AVX vectors and a cache line are. */
typedef struct Wide32 {
    _Alignas(32) float x[8];
} Wide32;

typedef struct Wide64 {
    _Alignas(64) int n;
} Wide64;
