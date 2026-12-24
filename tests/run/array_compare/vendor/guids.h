#ifndef GUIDS_H
#define GUIDS_H

#include <stdint.h>

typedef struct Guid {
    uint8_t kind;
    uint8_t data[4];
} Guid;

typedef struct Grid {
    int n;
    float m[2][2];
} Grid;

static inline Guid guid_of(int first) {
    Guid g;
    int i;
    g.kind = 1;
    for (i = 0; i < 4; i++) {
        g.data[i] = (uint8_t)(first + i);
    }
    return g;
}

static inline Grid grid_of(float first) {
    Grid g;
    g.n = 4;
    g.m[0][0] = first - 1.0f;
    g.m[0][1] = first;
    g.m[1][0] = first + 1.0f;
    g.m[1][1] = first + 2.0f;
    return g;
}

#endif
