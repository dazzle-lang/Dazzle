// What the Cranelift backend (crates/dz_clif) asks of a C compiler, once: the runtime
// beside which this is compiled is the C backend's, unchanged.
#include "dz_rt.h"

void dz_clif_blackbox(const void* p) { DZ_BLACKBOX(p); }

// The head of this thread's trace frames. Cranelift has no way to reach a thread's variable
// that TCC's linker knows, so a function asks once for where it is.
dz_trace_frame** dz_clif_trace(void) { return &dz_trace_top; }

// The program's own `#[thread_local]` statics, all together, each thread's made from what
// the program says they start as the first time the thread asks. This is compiled once for every
// program, so there is room here for few, and a program with more has them on the heap.
extern const unsigned char dz_clif_thread_start[];
// How many bytes they are, and how many of those the program says: the rest are zero.
extern const uint64_t dz_clif_thread_size[2];
typedef struct dz_clif_thread_block { uint64_t held[1024]; void* at; } dz_clif_thread_block;
static _Thread_local dz_clif_thread_block dz_clif_mine;
void* dz_clif_thread(void) {
    dz_clif_thread_block* mine = &dz_clif_mine;
    if (mine->at == NULL) {
        if (dz_clif_thread_size[0] <= sizeof mine->held) {
            mine->at = mine->held;
        } else {
            dz_thread_room(&mine->at, (size_t)dz_clif_thread_size[0]);
        }
        memcpy(mine->at, dz_clif_thread_start, (size_t)dz_clif_thread_size[1]);
    }
    return mine->at;
}

// `<math.h>`, some of which some C libraries define only there.
#define DZ_CLIF_1(name) \
    double dz_clif_##name(double x) { return name(x); } \
    float dz_clif_##name##f(float x) { return name##f(x); }
#define DZ_CLIF_2(name) \
    double dz_clif_##name(double x, double y) { return name(x, y); } \
    float dz_clif_##name##f(float x, float y) { return name##f(x, y); }
DZ_CLIF_1(sqrt)
DZ_CLIF_1(floor)
DZ_CLIF_1(ceil)
DZ_CLIF_1(round)
DZ_CLIF_1(trunc)
DZ_CLIF_1(sin)
DZ_CLIF_1(cos)
DZ_CLIF_1(tan)
DZ_CLIF_1(asin)
DZ_CLIF_1(acos)
DZ_CLIF_1(atan)
DZ_CLIF_1(exp)
DZ_CLIF_1(log)
DZ_CLIF_1(log2)
DZ_CLIF_1(log10)
DZ_CLIF_1(sinh)
DZ_CLIF_1(cosh)
DZ_CLIF_1(tanh)
DZ_CLIF_1(fabs)
DZ_CLIF_2(atan2)
DZ_CLIF_2(pow)
DZ_CLIF_2(fmod)
