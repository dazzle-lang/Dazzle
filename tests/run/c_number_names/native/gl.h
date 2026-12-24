/* Names a header gives its numbers (spec 15.2, D-0239), as OpenGL's do. */
#ifndef GL_H
#define GL_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef unsigned int GLenum;
typedef ptrdiff_t GLsizeiptr;
typedef long GLlong;
typedef float GLfloat;
typedef double GLdouble;
typedef bool GLbool;
typedef unsigned char u8;
typedef uint16_t GLushort;
/* A typedef of a typedef, and of one of those. */
typedef size_t gl_size;
typedef gl_size gl_count;
/* A number named as a tag is, written before it and after: the tag has the name. */
typedef int Early;
enum Early { EARLY_A = 1, EARLY_B = 2 };
enum Late { LATE_A = 3 };
typedef int Late;
/* A name Dazzle keeps for itself. */
typedef int match;

typedef struct Buffer { GLsizeiptr size; GLenum target; u8 tag[2]; } Buffer;
GLsizeiptr buffer_size(Buffer b);
long as_long(GLlong n);
gl_count counted(gl_count n);
#endif
