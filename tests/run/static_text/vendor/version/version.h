/* Text that lives as long as the program, as `glGetString`'s and `SDL_GetPlatform`'s does,
   and text that does not, as `SDL_GetError`'s does not (T-0421). The recipe names the first
   two in `static_text`. */
#ifndef VERSION_H
#define VERSION_H

static inline const char *version_name(void) { return "dazzle-test 1.2"; }

/* Bytes, as OpenGL's `const GLubyte *` are. */
static inline const unsigned char *version_renderer(void) {
    return (const unsigned char *)"software";
}

/* Overwritten by the next call: not static. */
static inline const char *version_last_error(void) {
    static char buf[32];
    static int n = 0;
    n += 1;
    buf[0] = (char)('0' + n % 10);
    buf[1] = 0;
    return buf;
}

#endif
