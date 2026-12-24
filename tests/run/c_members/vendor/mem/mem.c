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
