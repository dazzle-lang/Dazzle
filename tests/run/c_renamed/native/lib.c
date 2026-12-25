#include "lib.h"
#include <stdlib.h>

struct handle_s {
    int n;
};

int in_all = 5;

int match(const impl* v, int by) { return v->x * by; }
impl case_impl(int x) {
    impl v = {x};
    return v;
}
static int twice(int n) { return n * 2; }
Style style_of(int mut) {
    Style s = {twice, mut, 5};
    return s;
}
int run(const Style* s, int n) { return s->in ? s->in(n) + s->mut + (int)s->view : -1; }
Step next(Step s) { return s == STEP_END ? STEP_GO : (Step)(s + 1); }
int is_on(unsafe u) { return u == UNSAFE_ON; }
handle_s* open_it(int n) {
    handle_s* h = (handle_s*)malloc(sizeof(handle_s));
    if (h) h->n = n;
    return h;
}
int read_it(const handle_s* h) { return h->n; }
void close_it(handle_s* h) { free(h); }

int info(int size, struct info* out) {
    out->size = size;
    return 1;
}

int late(int by) {
    struct late l = { by };
    return l.by + 1;
}

struct conf conf = { 6 };

enum mode mode(int on) {
    return on ? MODE_ON : MODE_OFF;
}
