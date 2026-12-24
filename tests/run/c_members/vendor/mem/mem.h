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

MemVal mem_flag(bool b);
MemVal mem_whole(int64_t n);

#endif
