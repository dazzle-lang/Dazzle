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

static char *names[2] = {"one", "two"};

static int twice(int n) { return 2 * n; }

MemRow mem_row(void) {
    MemRow r = {0};
    r.tag = 1;
    r.n = 2;
    r.d = 3.5;
    r.xs[0] = 4;
    r.xs[1] = 5;
    r.xs[2] = 6;
    r.grid[1][2] = 12;
    r.dots[1].x = 21;
    r.dots[1].hits[1] = 23;
    r.names = names;
    r.step = twice;
    r.val = mem_flag(true);
    return r;
}

double mem_row_sum(const MemRow *r) {
    return r->tag + r->n + r->d + r->xs[0] + r->xs[1] + r->xs[2] + r->grid[1][2] + r->dots[1].x +
           r->dots[1].hits[1];
}

MemHook mem_hook;
MemHook mem_hooks[2];
MemHook mem_here;
MemHook mem_all_here[2];

void mem_run_hooks(void) {
    MemHook all[] = {mem_hook, mem_hooks[1], mem_here, mem_all_here[1]};
    for (int i = 0; i < 4; i++) {
        if (all[i]) {
            all[i](i);
        }
    }
}

_Bool mem_at(float to[3], const float *restrict from) {
    to[2] = *from;
    return 1;
}

int mem_sum(const int *xs, int8_t n) {
    int sum = 0;
    for (size_t i = 0; i < (size_t)n; i++) {
        sum += xs[i];
    }
    return sum;
}

int mem_dot(uint8_t n, const int *a, const int *b, uint16_t m) {
    int sum = 0;
    for (int i = 0; i < n && i < m; i++) {
        sum += a[i] * b[i];
    }
    return sum;
}
