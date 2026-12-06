/* C that C++ refuses (T-0405): `void *` assigned with no cast, `restrict`, and a field
   named `class`. Only C includes this header, so only C has to read it, and the importer
   reads it as C once C++ has refused it. Header-only: the generated C compiles it. */
#ifndef CONLY_H
#define CONLY_H

#include <stdlib.h>

typedef struct Shape {
    int class;
    int sides;
} Shape;

#define CONLY_SQUARE 4
/* A macro that is not a number, typed by asking C (`__auto_type`, not C++'s `auto`). */
#define CONLY_TRIANGLE ((Shape){2, 3})

static inline int *conly_fill(int n, int value) {
    int *p = malloc(sizeof(int) * (size_t)n);
    for (int i = 0; i < n; i++) {
        p[i] = value + i;
    }
    return p;
}

static inline int conly_sum(const int *restrict xs, int n) {
    int total = 0;
    for (int i = 0; i < n; i++) {
        total += xs[i];
    }
    return total;
}

static inline void conly_free(int *p) { free(p); }

static inline Shape conly_square(void) {
    Shape s = {1, CONLY_SQUARE};
    return s;
}

#endif
