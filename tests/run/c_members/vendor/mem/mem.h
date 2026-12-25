#ifndef MEM_H
#define MEM_H

#include <stdbool.h>
#include <stdint.h>

/* Members whose bytes are shared, constant, or a few bits. */
typedef union MemAny {
    uint32_t n;
    bool b;
    uint8_t raw[8];
} MemAny;

typedef struct MemFixed {
    const int k;
    int m;
} MemFixed;

typedef struct MemBits {
    unsigned on : 1;
    unsigned level : 4;
    int count;
} MemBits;

typedef enum MemKind { MEM_NONE = 0, MEM_INT, MEM_FLAG } MemKind;

typedef struct MemVal {
    MemKind kind;
    union {
        int64_t whole;
        bool flag;
        uint8_t raw[8];
    };
} MemVal;

/* A type with a tag inside a union without one. */
typedef struct MemNum {
    uint32_t tag;
    union {
        int32_t a;
        float b;
    };
} MemNum;

typedef union MemOuter {
    MemVal v;
    MemNum n;
    uint8_t raw[32];
} MemOuter;

/* A bitmap file's header, whose size no compiler puts at a multiple of 4. */
#pragma pack(push, 2)
typedef struct MemBmp {
    uint16_t type;
    uint32_t size;
    uint16_t spare[2];
    uint32_t start;
} MemBmp;
/* Packed, with bit-fields: compilers disagree on where they go, so it is a handle. */
typedef struct MemTight {
    uint8_t a;
    uint32_t low : 5;
    uint32_t high : 9;
    uint32_t last;
} MemTight;
#pragma pack(pop)

/* Packed with nothing out of its place: an ordinary struct. */
#pragma pack(push, 4)
typedef struct MemEven {
    uint32_t a;
    uint32_t b;
} MemEven;
#pragma pack(pop)

/* Packed to a byte, with arrays, one of a type so, and pointers the header spells its own way. */
#pragma pack(push, 1)
typedef struct MemDot {
    uint8_t tag;
    uint32_t x;
    uint32_t hits[2];
} MemDot;

typedef struct MemRow {
    uint8_t tag;
    uint32_t n;
    double d;
    uint32_t xs[3];
    uint16_t grid[2][3];
    MemDot dots[2];
    char **names;
    int (*step)(int);
    MemVal val;
} MemRow;
#pragma pack(pop)

MemRow mem_row(void);
double mem_row_sum(const MemRow *r);

MemBmp mem_bmp(uint32_t size);
uint32_t mem_bmp_end(const MemBmp *b);
uint32_t mem_bmp_sum(MemBmp b);
MemTight *mem_tight(uint32_t last);
uint32_t mem_tight_last(const MemTight *t);

/* Functions the library calls: on any thread, or, by its recipe, on the caller's alone. */
typedef void (*MemHook)(int);
extern MemHook mem_hook;
extern MemHook mem_hooks[2];
extern MemHook mem_here;
extern MemHook mem_all_here[2];
void mem_run_hooks(void);

/* C++ reads no `_Bool` or `restrict`, and an array parameter is a reference in Dazzle. */
_Bool mem_at(float to[3], const float *restrict from);

/* What the recipe's `spans` gives a slice, its length in a type narrower than any slice's. */
int mem_sum(const int *xs, int8_t n);
int mem_dot(uint8_t n, const int *a, const int *b, uint16_t m);

typedef uint8_t MemByte;
typedef long MemLong;
typedef int64_t MemId;

MemVal mem_flag(bool b);
MemVal mem_whole(int64_t n);

#endif
