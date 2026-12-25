#ifndef LIB_H
#define LIB_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Callbacks: called at once, kept for a later call, in a struct, in a global. */
typedef struct Desc {
    void (*tick)(void);
    void (*with)(int);
} Desc;
typedef struct Item {
    int k;
} Item;
extern void (*g_tick)(void);
extern Desc g_desc;
extern Desc g_descs[2];
void call(void (*f)(void));
void call_with(void (*f)(int), int n);
void later(void (*f)(void));
void now(void);
void run(const Desc *d);
void run_g(void);
void sort_items(Item *xs, size_t n, int (*cmp)(const Item *, const Item *));

/* A handle: the recipe's `owns` and `frees`. */
typedef struct Obj Obj;
Obj *obj_new(void);
void obj_free(Obj *o);
int obj_get(const Obj *o);

/* Globals, one a union with a tag, and calls that write them. */
typedef struct Val {
    int kind;
    union {
        int64_t whole;
        bool flag;
    };
} Val;
typedef struct Pt {
    int x, y;
} Pt;
extern Val g_val;
extern Val g_vals[2];
extern Pt g_pt;
void set_whole(int64_t n);
void set_flag(bool b);
void set_all(int64_t n);
void look(const bool *b);
void look_val(const Val *v);
#endif
