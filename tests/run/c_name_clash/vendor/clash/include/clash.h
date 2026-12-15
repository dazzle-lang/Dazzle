#ifndef CLASH_H
#define CLASH_H

typedef struct Pair {
    int a;
    int b;
} Pair;

typedef struct Pairs {
    Pair two[2];
} Pairs;

Pairs clash_pairs(void);

#endif
