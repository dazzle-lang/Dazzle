#include "gl.h"

GLsizeiptr buffer_size(Buffer b) {
    return b.size + (GLsizeiptr)b.target + b.tag[0] + b.tag[1];
}
long as_long(GLlong n) {
    return n;
}
gl_count counted(gl_count n) {
    return n + 1;
}
