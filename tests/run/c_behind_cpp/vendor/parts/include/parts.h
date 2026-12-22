/* What a C header puts between two compilers: variables, structs by value, bit-fields,
   callbacks and memory one side allocates and the other frees (T-0779). */
#ifndef PARTS_H
#define PARTS_H
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Neighbours of different types, which MSVC and GCC pack differently on Windows. */
typedef struct PartsBits {
    uint8_t kind : 4;
    uint32_t level : 4;
    uint64_t wide : 40;
} PartsBits;

/* A `bool` and an 8-bit field share a byte with MSVC, which goes by their size. */
typedef struct PartsFlags {
    bool on : 1;
    uint8_t mode : 7;
    uint8_t after;
} PartsFlags;

typedef struct PartsSmall { float x, y; } PartsSmall;
typedef struct PartsOdd { uint8_t bytes[3]; } PartsOdd;
typedef struct PartsLarge { double d; int32_t i; float f; } PartsLarge;

typedef int32_t (*PartsStep)(int32_t value);
typedef PartsLarge (*PartsVisit)(PartsLarge large, PartsSmall small, float scale);

/* Variables: a number, an array, and a function the library points at itself, glad's way. */
extern int32_t parts_count;
extern int32_t parts_table[3];
extern PartsStep parts_step_ptr;
#define parts_step parts_step_ptr

PartsBits parts_bits(void);
int32_t parts_bits_sum(PartsBits bits);
PartsFlags parts_flags(PartsFlags flags);
PartsSmall parts_small(PartsSmall a, float by);
PartsOdd parts_odd(PartsOdd odd, int32_t add);
PartsLarge parts_large(int32_t before, PartsLarge large, double after);
PartsLarge parts_visit(PartsVisit visit, PartsLarge large);

/* `n` numbers the caller frees with C's `free`, and one that frees what the caller made. */
int32_t *parts_make(int32_t n);
int32_t parts_take(int32_t *xs, int32_t n);

#ifdef __cplusplus
}
#endif
#endif
