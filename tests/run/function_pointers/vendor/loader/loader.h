/* A loader as SDL2's `SDL_GL_GetProcAddress` is one (T-0094): it hands back a function's
   address as `void *`, and a typedef names the function's real type, as glad's do. */
#ifndef LOADER_H
#define LOADER_H

#include <stddef.h>
#include <stdint.h>
#include <string.h>

typedef int (*AddProc)(int, int);
typedef int (*ScaleProc)(int);

static inline int loader_add(int a, int b) { return a + b; }
static inline int loader_triple(int x) { return 3 * x; }

/* The address of the named function, or null: through an integer, as C has no portable
   conversion from a function pointer to `void *`. */
static inline void *loader_find(const char *name) {
    if (strcmp(name, "add") == 0) {
        return (void *)(uintptr_t)&loader_add;
    }
    if (strcmp(name, "triple") == 0) {
        return (void *)(uintptr_t)&loader_triple;
    }
    return NULL;
}

/* A C function that takes the typedef'd type. */
static inline int loader_apply(ScaleProc f, int x) { return f(x); }

/* One that returns it, one that hands it to a callback, and one that calls what it is given. */
static inline AddProc loader_given(void) { return loader_add; }
static inline int loader_hand(int (*with)(AddProc)) { return with(loader_add); }
static inline int loader_total(AddProc f) { return f(1, 2); }

#endif
