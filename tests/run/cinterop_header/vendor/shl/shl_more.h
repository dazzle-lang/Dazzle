/* A second single header that needs the first before it, as `sokol_gl.h` needs
   `sokol_gfx.h`: it refuses to compile alone, and its implementation is switched on by the
   same define. The recipe lists both in `header`, in this order, and `dz` includes them so
   in its one unit (spec §15.1, T-0093). */
#ifndef SHL_MORE_H
#define SHL_MORE_H

#ifndef SHL_H
#error "include shl.h before shl_more.h"
#endif

#ifdef __cplusplus
extern "C" {
#endif

SHLDEF int shl_quadruple(int v);

#ifdef SHL_IMPLEMENTATION
SHLDEF int shl_quadruple(int v) { return shl_double(shl_double(v)); }
#endif

#ifdef __cplusplus
}
#endif

#endif
