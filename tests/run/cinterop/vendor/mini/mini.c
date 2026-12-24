#include "mini.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef MINI_SCALE
#error "MINI_SCALE comes from the recipe's `defines` in dazzle.toml"
#endif

int mini_scale(int v) { return v * MINI_SCALE; }

static char mini_logged[128];

int mini_log(int level, const char *fmt, ...) {
    char text[100];
    va_list args;
    va_start(args, fmt);
    vsnprintf(text, sizeof text, fmt, args);
    va_end(args);
    return snprintf(mini_logged, sizeof mini_logged, "[%d] %s", level, text);
}

const char *mini_last_log(void) { return mini_logged; }

int mini_count_args(int n, ...) { return n; }

MiniVec2 mini_add(MiniVec2 a, MiniVec2 b) {
    MiniVec2 r;
    r.x = a.x + b.x;
    r.y = a.y + b.y;
    return r;
}

float mini_length_sq(MiniVec2 v) { return v.x * v.x + v.y * v.y; }

int mini_sides(MiniShape s) { return s == MINI_CIRCLE ? 0 : 4; }

void mini_fill(int *out, int n, int value) {
    for (int i = 0; i < n; ++i) {
        out[i] = value;
    }
}

int mini_sum(const int *xs, int n) {
    int total = 0;
    for (int i = 0; i < n; ++i) {
        total += xs[i];
    }
    return total;
}

const char *mini_name(void) { return "mini"; }

MiniEvent mini_event(int pressed) {
    MiniEvent e;
    e.kind = 1;
    e.pressed = pressed;
    return e;
}

void mini_upper(char *text) {
    for (int i = 0; text[i] != '\0'; ++i) {
        if (text[i] >= 'a' && text[i] <= 'z') {
            text[i] = (char)(text[i] - 'a' + 'A');
        }
    }
}

static char mini_shouted[] = "HEY";
char *mini_hey(void) { return mini_shouted; }

static char mini_first[] = "one";
static char mini_second[] = "two";
static char *mini_both[] = { mini_first, mini_second };
const char *mini_name_with(MiniNamer namer, const char *base) {
    if (namer == NULL) return "unnamed";
    const char *name = namer(base);
    return name == NULL ? "null" : name;
}

MiniWords mini_two_words(void) {
    MiniWords w = { mini_both, 2 };
    return w;
}

void mini_upper_all(char **words, int n) {
    for (int i = 0; i < n; ++i) mini_upper(words[i]);
}

long mini_long_sum(const long *values, int n) {
    long total = 0;
    for (int i = 0; i < n; ++i) {
        total += values[i];
    }
    return total;
}

int mini_apply(MiniMap map, int value) { return map(value); }

int mini_hooked(MiniHooks hooks) { return hooks.on_value ? hooks.on_value(hooks.base) : -1; }

static int negate(int value) { return -value; }

MiniMap mini_pick(int which) { return which == 1 ? negate : NULL; }

MiniFlags mini_flags(void) {
    MiniFlags f;
    f.visible = 1;
    f.level = 5;
    f.samples[0] = 1;
    f.samples[1] = 2;
    f.samples[2] = 3;
    f.samples[3] = 4;
    return f;
}

int mini_sample_sum(const MiniFlags *f) {
    int total = 0;
    for (int i = 0; i < 4; ++i) {
        total += f->samples[i];
    }
    return total;
}

MiniValue mini_int_value(int n) {
    MiniValue v;
    v.as_int = n;
    return v;
}

int mini_read_int(const MiniValue *v) { return v->as_int; }

/* The handle's definition lives here, where only the library can see it. */
struct MiniCounter {
    int n;
};

static struct MiniCounter the_counter;

MiniCounter *mini_counter(void) { return &the_counter; }

void mini_bump(MiniCounter *c) { c->n += 1; }

int mini_count(const MiniCounter *c) { return c->n; }

MiniCounter *mini_counter_new(int start) {
    MiniCounter *c = malloc(sizeof *c);
    c->n = start;
    return c;
}

void mini_counter_free(MiniCounter *c) { free(c); }

MiniConfig mini_config(void) {
    MiniConfig c = {0};
    c.rate = 100;
    c.output.channels = 2;
    c.output.gain.left = 3;
    return c;
}

int mini_config_total(const MiniConfig *c) {
    return c->rate + c->output.channels + c->output.gain.left + c->output.gain.right;
}

int mini_length(const char *s) {
    int n = 0;
    while (s[n] != '\0') {
        ++n;
    }
    return n;
}

static void shout(char *text, int n) {
    for (int i = 0; i < n; i++) {
        if (text[i] >= 'a' && text[i] <= 'z') text[i] = (char)(text[i] - 'a' + 'A');
    }
}

MiniShoutProc mini_shout_ptr = shout;

static const int *watched;

void mini_watch(const int *value) { watched = value; }

int mini_watched(void) { return watched ? *watched : -1; }

int mini_frames = 2;
int mini_table[3] = {1, 2, 3};

int mini_frames_seen(void) { return mini_frames + mini_table[1]; }

MiniOffset mini_offset(MiniOffset from) { return from + 1; }

static int texts_out;

const char *mini_copy_text(const char *text) {
    size_t n = strlen(text) + 1;
    char *copy = malloc(n);
    if (copy) {
        memcpy(copy, text, n);
        texts_out++;
    }
    return copy;
}

void mini_release(void *memory) {
    if (memory) {
        texts_out--;
        free(memory);
    }
}

int mini_texts_out(void) { return texts_out; }

static unsigned int mini_glyph_rows[8] = {1, 2, 3, 4, 10, 20, 30, 40};

unsigned int *mini_glyphs(void) { return mini_glyph_rows; }
