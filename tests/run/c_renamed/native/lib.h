#pragma once
#include <stdint.h>
// Names Dazzle keeps for itself, and some a program would rather not write.
#ifdef __cplusplus
extern "C" {
#endif

typedef struct impl {
    int x;
} impl;

typedef struct Style {
    int (*in)(int);
    int mut;
    unsigned view : 3;
} Style;

typedef union Word {
    uint32_t view;
    uint8_t bytes[4];
} Word;

typedef enum Step { STEP_GO, defer, STEP_END } Step;

typedef enum unsafe { UNSAFE_ON = 4 } unsafe;

#define OLD_COUNT 3

typedef struct handle_s handle_s;

/* C keeps a type's name apart from a function's and a variable's. */
struct info { int size; };
int info(int size, struct info* out);
int late(int by);
struct late { int by; };
struct conf { int level; };
extern struct conf conf;
enum mode { MODE_OFF, MODE_ON };
enum mode mode(int on);

int match(const impl* v, int by);
impl case_impl(int x);
Style style_of(int mut);
int run(const Style* s, int n);
Step next(Step s);
int is_on(unsafe u);
handle_s* open_it(int n);
int read_it(const handle_s* h);
void close_it(handle_s* h);
extern int in_all;

#ifdef __cplusplus
}
#endif
