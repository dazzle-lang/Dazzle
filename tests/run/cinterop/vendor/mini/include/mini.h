/* A small C library for M7a's end-to-end test (spec §15.1): vendored as source, never
   prebuilt, and compiled by `dz`. Each declaration is one shape the importer maps. */
#ifndef MINI_H
#define MINI_H

#ifdef __cplusplus
extern "C" {
#endif

#define MINI_VERSION 7
#define MINI_HALF 0.5f

typedef struct MiniVec2 {
    float x;
    float y;
} MiniVec2;

typedef enum MiniShape {
    MINI_CIRCLE = 1,
    MINI_SQUARE = 4
} MiniShape;

/* Two names of one value, as C headers often have (T-0842). */
typedef enum MiniColour {
    MINI_RED = 1,
    MINI_CRIMSON = 1,
    MINI_BLUE
} MiniColour;

int mini_scale(int v);

/* A variadic function of printf's kind, its format the last fixed parameter: imported as
   taking one text, which the call passes after a "%s" (spec §15.2, T-0008). Returns how
   many characters it wrote. One that is variadic but not printf's kind is left out. */
#if defined(__GNUC__) || defined(__clang__)
#define MINI_PRINTF(n) __attribute__((format(printf, n, n + 1)))
#else
#define MINI_PRINTF(n)
#endif
int mini_log(int level, const char *fmt, ...) MINI_PRINTF(2);
int mini_count_args(int n, ...);
const char *mini_last_log(void);
MiniVec2 mini_add(MiniVec2 a, MiniVec2 b);
float mini_length_sq(MiniVec2 v);
int mini_sides(MiniShape s);
void mini_fill(int *out, int n, int value);
int mini_sum(const int *xs, int n);
const char *mini_name(void);
int mini_length(const char *s);

/* A handle: declared here and never defined, the way RGFW's window and C's `FILE` are.
   Dazzle imports it as an opaque type — passed as a pointer, never held by value, since
   nothing outside this library knows its size (spec §15.2). */
typedef struct MiniCounter MiniCounter;

/* `char *` is a writable C string. Dazzle's `^mut i8` is the right type but a different
   C++ one — `int8_t` is `signed char` — so the call is cast at the boundary (spec §15.2). */
void mini_upper(char *text);
/* An array of mutable C strings, raygui's GuiListViewEx's way: char ** against int8_t **. */
void mini_upper_all(char **words, int n);
/* A `char *` result, and a struct holding `char **`: read as Dazzle's `int8_t` pointers, cast. */
char *mini_hey(void);
typedef struct MiniWords { char **words; int count; } MiniWords;
MiniWords mini_two_words(void);
/* A callback whose result is a `char *`, which Dazzle gives as an `int8_t *`; NULL names
   nothing, and is a `none` no other line of the program names the type of (T-0702). */
typedef char *(*MiniNamer)(const char *base);
const char *mini_name_with(MiniNamer namer, const char *base);
long mini_long_sum(const long *values, int n);

/* A callback: a function pointer, which is Dazzle's `(fn(i32) -> i32)?` (spec §15.2). */
typedef int (*MiniMap)(int value);

int mini_apply(MiniMap map, int value);

/* A function pointer C may leave null: a field, and a result. Dazzle's `fn(i32) -> i32?`,
   null for `none` (spec §15.2, T-0381). */
typedef struct MiniHooks { MiniMap on_value; int base; } MiniHooks;
int mini_hooked(MiniHooks hooks);
MiniMap mini_pick(int which);

/* A struct with a C array member and bit-fields — the shapes raylib's `Matrix` and many
   device structs are built from (spec §15.2). */
typedef struct MiniFlags {
    unsigned int visible : 1;
    unsigned int level : 3;
    int samples[4];
} MiniFlags;

/* An anonymous union written inside a struct: C makes its members members of the struct
   itself, so `e.pressed` reads the same memory as `e.moved` (spec §15.2). */
typedef struct MiniEvent {
    int kind;
    union {
        int pressed;
        float moved;
    };
} MiniEvent;

MiniEvent mini_event(int pressed);

MiniFlags mini_flags(void);
int mini_sample_sum(const MiniFlags *f);

/* A C union: its members are the same memory, as RGFW's event is (spec §15.2). */
typedef union MiniValue {
    int as_int;
    float as_float;
} MiniValue;

MiniValue mini_int_value(int n);
int mini_read_int(const MiniValue *v);

MiniCounter *mini_counter(void);
void mini_bump(MiniCounter *c);
int mini_count(const MiniCounter *c);

/* A handle the library allocates and frees: the recipe's `frees` names `mini_counter_free`,
   so a counter given to it is gone, as a moved value is (spec §15.1, T-0378). */
MiniCounter *mini_counter_new(int start);
void mini_counter_free(MiniCounter *c);

/* A field whose struct has no name at all, as miniaudio's `ma_device_config::playback`
   is, with another nested inside it. Dazzle names them `MiniConfig_output` and
   `MiniConfig_output_gain`; C++ spells them through `decltype` (spec §15.2). */
typedef struct MiniConfig {
    int rate;
    struct {
        int channels;
        struct {
            int left, right;
        } gain;
    } output;
} MiniConfig;

MiniConfig mini_config(void);
int mini_config_total(const MiniConfig *c);

/* A function reached through a global function pointer and a macro naming it, as a loader
   such as glad declares every OpenGL function: `mini_shout` is `mini_shout_ptr`. Its
   `char *` is `int8_t *` to Dazzle, so the pointer's C++ type is not the Dazzle one. */
typedef void (*MiniShoutProc)(char *text, int n);
extern MiniShoutProc mini_shout_ptr;
#define mini_shout mini_shout_ptr

/* A function that keeps the pointer it is given past the call, as a library keeps a buffer
   it reads later. The recipe lists it in `keeps`, so calling it is `unsafe` (spec §15.2). */
void mini_watch(const int *value);
int mini_watched(void);

/* Global variables, which Dazzle reads and writes as statics of their types, by their C
   names (spec §7.7, §15.2; T-0364). `mini_frames_seen` reads them back on C's side. */
extern int mini_frames;
extern int mini_table[3];
/* Two glyphs of four rows each, a table C keeps for the whole program, as raygui keeps its
   icons: viewed as a `const &[][4]u32` (D-0176). */
unsigned int *mini_glyphs(void);
int mini_frames_seen(void);

/** A name for a number, which is 32 bits with some compilers and 64 with others (D-0239). */
typedef long MiniOffset;
MiniOffset mini_offset(MiniOffset from);

/* Text the caller gives back to be freed, through a `void *`, as SDL's `SDL_free` takes it. */
const char *mini_copy_text(const char *text);
void mini_release(void *memory);
int mini_texts_out(void);

#ifdef __cplusplus
}

/* sokol's headers add a reference overload beside each pointer function when compiled as
   C++. A call written `mini_config_total(&c)` must still reach the pointer one, rather than
   find the pair ambiguous (spec §15.3). */
inline int mini_config_total(const MiniConfig &c) { return mini_config_total(&c); }
#endif

#endif
