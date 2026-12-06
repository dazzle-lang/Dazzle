/* Types with no tag of their own, named only by a typedef: C spells them `Event` and
   `Value`, never `struct Event`, which does not exist (T-0404). libclang 16 and later spell
   such a struct by its typedef's name and do not call it anonymous, so the importer finds
   them by the missing tag instead. Header-only, so the generated C is what compiles it. */
#ifndef UNTAGGED_H
#define UNTAGGED_H

#include <stdint.h>

typedef struct {
    uint32_t type;
    int32_t key;
} Event;

typedef union {
    int32_t i;
    uint32_t u;
} Value;

/* A tagged struct beside them, which C does spell `struct Tagged`. */
typedef struct Tagged {
    int32_t n;
} Tagged;

#define EV_QUIT 1

static inline int32_t untagged_kind(const Event *e) { return (int32_t)e->type; }
static inline Event untagged_make(int32_t key) {
    Event e = {2, key};
    return e;
}
static inline uint32_t untagged_bits(Value v) { return v.u; }
static inline int32_t untagged_tagged(Tagged t) { return t.n + 1; }

#endif
