#pragma once
enum { ANON_A = 1, ANON_B = 7, ANON_NEG = -3 };
struct Later;
typedef struct Out {
    struct In { int k; struct Deep { short d; } deep; } in_;
    enum Kind { KIND_ONE = 1, KIND_TWO } kind;
    enum { OUT_MIN, OUT_MAX = 12 } limit;
    union Cell { int i; float f; } cell;
    struct { struct Inmost { int z; } a; } plain;
    struct Later { int w; } later;
} Out;
static inline int in_k(const struct In* in_) { return in_->k; }
static inline int later_w(const struct Later* l) { return l->w; }
static inline enum Kind next_kind(enum Kind k) { return k == KIND_ONE ? KIND_TWO : KIND_ONE; }
