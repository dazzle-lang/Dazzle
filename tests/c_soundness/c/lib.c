#include "lib.h"
#include <stdlib.h>

void (*g_tick)(void);
Desc g_desc;
Desc g_descs[2];
static void (*kept)(void);

void call(void (*f)(void)) { f(); }
void call_with(void (*f)(int), int n) { f(n); }
void later(void (*f)(void)) { kept = f; }
void now(void) {
    if (kept) kept();
}
void run(const Desc *d) {
    if (d->tick) d->tick();
    if (d->with) d->with(3);
}
void run_g(void) {
    if (g_tick) g_tick();
    run(&g_desc);
    run(&g_descs[0]);
    run(&g_descs[1]);
}
void sort_items(Item *xs, size_t n, int (*cmp)(const Item *, const Item *)) {
    size_t i, j;
    for (i = 0; i < n; i++)
        for (j = i + 1; j < n; j++)
            if (cmp(&xs[j], &xs[i]) < 0) {
                Item t = xs[i];
                xs[i] = xs[j];
                xs[j] = t;
            }
}

struct Obj {
    int n;
};
Obj *obj_new(void) {
    static int made;
    Obj *o = (Obj *)malloc(sizeof *o);
    if (!o) abort();
    o->n = ++made;
    return o;
}
void obj_free(Obj *o) { free(o); }
int obj_get(const Obj *o) { return o->n; }

Val g_val;
Val g_vals[2];
Pt g_pt;
void set_whole(int64_t n) {
    g_val.kind = 1;
    g_val.whole = n;
    g_vals[0] = g_val;
    g_pt.x = (int)n;
}
void set_flag(bool b) {
    g_val.kind = 2;
    g_val.flag = b;
    g_vals[0] = g_val;
}
void set_all(int64_t n) {
    for (int i = 0; i < 2; i++) {
        g_vals[i].kind = 1;
        g_vals[i].whole = n;
    }
}
void look(const bool *b) { (void)*b; }
void look_val(const Val *v) { (void)v->kind; }
