// A program whose code can be swapped while it runs (`dz dev`, T-1580; `hot.rs` says what the
// compiler writes for it). This library, the runtime, is loaded once and stays, with the program's
// state. The program's own code is a library of its own, and new code is one more: what was made by
// the old goes on being used, by the new.
#if defined(DZ_SWAP)
#include <stdio.h>
#if defined(_WIN32)
#include <windows.h>
#include <share.h>
#else
#include <dlfcn.h>
#include <sys/stat.h>
#endif

#define DZ_HOT_MOST 4096
static const dz_hot_code* dz_hot_codes[DZ_HOT_MOST];
static size_t dz_hot_count;

// What `Rc`s share and has been reloaded since the last swap, in a table by address: there may be a
// thousand handles to one value, and a thousand values.
static const void** dz_hot_met;
static size_t dz_hot_met_count, dz_hot_met_room;

bool dz_native_reload_first(uint8_t* at) {
    if (dz_hot_met_count == 0 && dz_hot_met_room != 0) {
        memset(dz_hot_met, 0, dz_hot_met_room * sizeof *dz_hot_met);
    }
    if (dz_hot_met_count * 2 >= dz_hot_met_room) {
        const void** old = dz_hot_met;
        const size_t had = dz_hot_met_room;
        dz_hot_met_room = had == 0 ? 256 : had * 2;
        dz_hot_met = calloc(dz_hot_met_room, sizeof *dz_hot_met);
        if (dz_hot_met == NULL) { dz_panic("no memory left to reload the program in"); }
        dz_hot_met_count = 0;
        for (size_t i = 0; i < had; i++) {
            if (old[i] != NULL) { (void)dz_native_reload_first((uint8_t*)(uintptr_t)old[i]); }
        }
        free(old);
    }
    size_t i = ((uintptr_t)at >> 4) * 11400714819323198485u % dz_hot_met_room;
    while (dz_hot_met[i] != NULL) {
        if (dz_hot_met[i] == at) { return false; }
        i = (i + 1) % dz_hot_met_room;
    }
    dz_hot_met[i] = at;
    dz_hot_met_count++;
    return true;
}

// The newest code's: a thread's own statics are one, whichever version made them.
void dz_thread_statics_drop(void) {
    if (dz_hot_count != 0) { dz_hot_codes[dz_hot_count - 1]->thread_statics_drop(); }
}

#if defined(_WIN32)
// `path` is UTF-8, as every path a Dazzle program has: the user's own folder may hold any letter.
static const wchar_t* dz_hot_wide(const char* path, wchar_t* wide) {
    if (MultiByteToWideChar(CP_UTF8, 0, path, -1, wide, 4300) == 0) { wide[0] = 0; }
    return wide;
}
#endif

// Nothing here is freed before the program ends, nor is a library ever closed: text the state holds
// may be a literal in one, and a thread may be running a function of it.
static const dz_hot_code* dz_hot_open(const char* path, char* why, size_t room) {
#if defined(_WIN32)
    wchar_t wide[4300];
    HMODULE library = LoadLibraryW(dz_hot_wide(path, wide));
    if (library == NULL) {
        snprintf(why, room, "Windows cannot load %s (error %lu)", path, GetLastError());
        return NULL;
    }
    FARPROC found = GetProcAddress(library, "dz_hot_code_here");
#else
    void* library = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (library == NULL) {
        snprintf(why, room, "%s", dlerror());
        return NULL;
    }
    void* found = dlsym(library, "dz_hot_code_here");
#endif
    if (found == NULL) {
        snprintf(why, room, "%s has no code to swap in", path);
        return NULL;
    }
    const dz_hot_code* (*here)(void);
    memcpy(&here, &found, sizeof here);
    return here();
}

static bool dz_hot_same(const char* a, const char* b) { return strcmp(a, b) == 0; }

// The line of `text` that starts as `line` does, up to its first `n` bytes and what ends them; NULL
// if none does.
static const char* dz_hot_line(const char* text, const char* line, size_t n) {
    while (*text != 0) {
        if (strncmp(text, line, n) == 0) { return text; }
        text += strcspn(text, "\n");
        text += *text == '\n';
    }
    return NULL;
}

// What of `text`'s lines `other` does not have as they are; NULL if it has them all.
static const char* dz_hot_only(const char* text, const char* other) {
    while (*text != 0) {
        const size_t n = strcspn(text, "\n") + 1;
        if (dz_hot_line(other, text, n) == NULL) { return text; }
        text += n;
    }
    return NULL;
}

// Says how a type described as `was` differs from what it is now, `is`. A line is a field or a variant,
// its name, `: ` and its type, and after a tab what is only for C.
static void dz_hot_differs(const char* was, const char* is, char* why, size_t room, const char* type) {
    const char* gone = dz_hot_only(was, is);
    const char* new = dz_hot_only(is, was);
    if (new != NULL) {
        const int n = (int)strcspn(new, "\t\n");
        const size_t name = strcspn(new, ":=\t\n");
        const char* old = new[name] == '\n' ? NULL : dz_hot_line(was, new, name + 1);
        // What a reader sees of it is the same: another type by that name, or what it says.
        if (old != NULL && (int)strcspn(old, "\t\n") == n && strncmp(old, new, (size_t)n) == 0) {
            snprintf(why, room, "`%s` has changed: %.*s", type, n, new);
        } else if (old != NULL) {
            snprintf(why, room, "`%s` had `%.*s`, which is now `%.*s`", type, (int)strcspn(old, "\t\n"), old, n, new);
        } else {
            snprintf(why, room, "`%s` now has `%.*s`", type, n, new);
        }
    } else if (gone != NULL) {
        snprintf(why, room, "`%s` no longer has `%.*s`", type, (int)strcspn(gone, "\t\n"), gone);
    } else {
        snprintf(why, room, "`%s` has its parts in another order", type);
    }
}

// The type table's row `id`: the newest code's that has the type. A `Type` the state holds may be of one
// that only code before it names.
const void* dz_reflect_entry(uint32_t id) {
    for (size_t c = dz_hot_count; c-- > 0;) {
        const void* row = dz_hot_codes[c]->type_row(id);
        if (row != NULL) { return row; }
    }
    dz_panic("a `Type` that names no type");
    return NULL;
}

// Room for the state at the start: a new field may make it larger, and what has its address, a C library
// that calls the program, keeps it.
#define DZ_HOT_ALIGN 64
static size_t dz_hot_room;
#endif
