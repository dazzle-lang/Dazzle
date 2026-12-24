#include "mem.h"

#include <string.h>

MemVal mem_flag(bool b) {
    MemVal v;
    memset(&v, 0, sizeof v);
    v.kind = MEM_FLAG;
    v.flag = b;
    return v;
}

MemVal mem_whole(int64_t n) {
    MemVal v;
    memset(&v, 0, sizeof v);
    v.kind = MEM_INT;
    v.whole = n;
    return v;
}

MemBmp mem_bmp(uint32_t size) {
    MemBmp b = {0x4d42, size, {1, 2}, 54};
    return b;
}

uint32_t mem_bmp_end(const MemBmp *b) { return b->start + b->size; }

uint32_t mem_bmp_sum(MemBmp b) { return b.type + b.size + b.spare[1]; }

static MemTight tight;

MemTight *mem_tight(uint32_t last) {
    tight.last = last;
    return &tight;
}

uint32_t mem_tight_last(const MemTight *t) { return t->last; }
