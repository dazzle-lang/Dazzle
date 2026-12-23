#pragma once
typedef float vec4[4];
typedef vec4 mat4[4];
typedef int (*Cb)(int);
static inline void ident(float m[4][4]) {
    for (int i = 0; i < 16; ++i) { m[i / 4][i % 4] = i / 4 == i % 4 ? 1.0f : 0.0f; }
}
static inline float trace(const float m[4][4]) { return m[0][0] + m[1][1] + m[2][2] + m[3][3]; }
static inline float trace_mat(const mat4 m) { return m[0][0] + m[1][1] + m[2][2] + m[3][3]; }
static inline void scale(vec4 m[4], float by) {
    for (int i = 0; i < 4; ++i) { m[i][i] *= by; }
}
static inline int cube(const int m[2][3][4]) { return m[1][2][3]; }
static inline float row(const float (*m)[4], int n) { return m[0][n]; }
static inline void put(float (*m)[4], int n, float v) { m[0][n] = v; }
static inline int call_one(Cb f[2], int n) { return f[1](n); }
static inline int call_raw(int (*f[2])(int), int n) { return f[0](n); }
typedef struct Grid {
    float m[4][4];
    const int k[2][2];
} Grid;
typedef struct Letters {
    char a;
    long n;
    long long wide;
    unsigned char b;
    char text[4];
} Letters;
static inline int letter(const Letters* l) { return l->a; }
static inline float corner(const Grid* g) { return g->m[3][3]; }
