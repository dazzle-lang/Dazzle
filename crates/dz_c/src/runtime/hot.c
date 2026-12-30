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

// Whether what `old` made can be the new code's. `why` says what has changed if not.
static bool dz_hot_fits_one(const dz_hot_code* old, const dz_hot_code* new, char* why, size_t room) {
    // Both are in order of their names.
    size_t i = 0, j = 0;
    while (i < old->type_count && j < new->type_count) {
        const int c = strcmp(old->types[i].name, new->types[j].name);
        if (c == 0) {
            if (!dz_hot_same(old->types[i].is, new->types[j].is)) {
                dz_hot_differs(old->types[i].is, new->types[j].is, why, room, new->types[j].shown);
                return false;
            }
            i++;
            j++;
        } else if (c < 0) {
            i++;
        } else {
            j++;
        }
    }
    if (!dz_hot_same(old->state, new->state) || old->state_size != new->state_size) {
        snprintf(why, room, "`start` gives another type");
        return false;
    }
    for (i = 0; i < new->static_count; i++) {
        for (j = 0; j < old->static_count; j++) {
            if (!dz_hot_same(new->statics[i].name, old->statics[j].name)) { continue; }
            if (!dz_hot_same(new->statics[i].type, old->statics[j].type)) {
                snprintf(why, room, "the static `%s` has another type", new->statics[i].name);
                return false;
            }
            break;
        }
    }
    return true;
}

// All of the code there has been, not the last alone: what the first made may be there still, of a type
// the ones between did not have.
static bool dz_hot_fits(const dz_hot_code* new, char* why, size_t room) {
    for (size_t c = dz_hot_count; c-- > 0;) {
        if (!dz_hot_fits_one(dz_hot_codes[c], new, why, room)) { return false; }
    }
    return true;
}

// `new` in the place of the code there is, all of which stays loaded. A static is the one the first
// code with it made; one only `new` has is its own, built by its `statics_init`. A function or a table is
// the new code's where the types it is of are the same. The state's are, or `dz_hot_fits` says no; a
// thread may have others of its own, and goes on with what it started with.
static void dz_hot_join(const dz_hot_code* new) {
    for (size_t i = 0; i < new->static_count; i++) {
        for (size_t c = dz_hot_count; c-- > 0;) {
            const dz_hot_code* old = dz_hot_codes[c];
            size_t j = 0;
            while (j < old->static_count
                   && !(dz_hot_same(old->statics[j].name, new->statics[i].name)
                        && dz_hot_same(old->statics[j].type, new->statics[i].type))) {
                j++;
            }
            if (j < old->static_count) {
                *new->statics[i].at = *old->statics[j].at;
                break;
            }
        }
    }
    for (size_t c = 0; c < dz_hot_count; c++) {
        const dz_hot_code* old = dz_hot_codes[c];
        for (size_t j = 0; j < old->fn_count; j++) {
            for (size_t i = 0; i < new->fn_count; i++) {
                if (dz_hot_same(old->fns[j].name, new->fns[i].name)
                    && dz_hot_same(old->fns[j].type, new->fns[i].type)) {
                    *old->fns[j].slot = *new->fns[i].slot;
                    break;
                }
            }
        }
        for (size_t j = 0; j < old->table_count; j++) {
            for (size_t i = 0; i < new->table_count; i++) {
                if (dz_hot_same(old->tables[j].name, new->tables[i].name)
                    && dz_hot_same(old->tables[j].type, new->tables[i].type)) {
                    // A word at a time: another thread may be calling through it.
                    void* volatile* to = (void* volatile*)old->tables[j].at;
                    void* const* from = (void* const*)new->tables[i].at;
                    for (size_t w = 0; w < old->tables[j].size / sizeof(void*); w++) { to[w] = from[w]; }
                    break;
                }
            }
        }
    }
    dz_hot_codes[dz_hot_count++] = new;
    new->statics_init();
}

// Two values of a function type are the same function, though each version of the code has an address
// of its own for it.
dz_hot_any dz_hot_fn_of(dz_hot_any f) {
    for (size_t c = 0; c < dz_hot_count; c++) {
        const dz_hot_code* code = dz_hot_codes[c];
        for (size_t i = 0; i < code->fn_count; i++) {
            if (code->fns[i].here == f) { return *code->fns[i].slot; }
        }
    }
    return f;
}

static void dz_hot_statics_drop(void) {
    // The newest first. A static the code after it has too is dropped already, and says so.
    for (size_t c = dz_hot_count; c-- > 0;) { dz_hot_codes[c]->statics_drop(); }
}

// What `dz dev` and the program tell each other, each in a file the other reads: the library to take
// next, and what became of it.
static FILE* dz_hot_file(const char* path, const char* mode) {
#if defined(_WIN32)
    wchar_t wide[4300], how[8];
    // `dz dev` may be putting another in its place at that moment.
    return _wfsopen(dz_hot_wide(path, wide), dz_hot_wide(mode, how), _SH_DENYNO);
#else
    return fopen(path, mode);
#endif
}

static char* dz_hot_read(const char* path) {
    FILE* f = dz_hot_file(path, "rb");
    if (f == NULL) { return NULL; }
    char* text = (char*)calloc(1, 4096);
    if (text != NULL && fread(text, 1, 4095, f) == 0) {
        free(text);
        text = NULL;
    }
    fclose(f);
    if (text != NULL) { text[strcspn(text, "\r\n")] = 0; }
    return text;
}

// `word` is what became of the library `code`, and `why` says more: a line each.
static void dz_hot_say(const char* folder, const char* word, const char* code, const char* why) {
    char path[4200], made[4200];
    snprintf(path, sizeof path, "%s/answer", folder);
    snprintf(made, sizeof made, "%s/answer.new", folder);
    FILE* f = dz_hot_file(made, "wb");
    if (f == NULL) { return; }
    fprintf(f, "%s\n%s\n%s", word, code, why);
    fclose(f);
#if defined(_WIN32)
    wchar_t from[4300], to[4300];
    dz_hot_wide(made, from);
    dz_hot_wide(path, to);
    for (int i = 0; i < 100 && !MoveFileExW(from, to, MOVEFILE_REPLACE_EXISTING); i++) { Sleep(1); }
#else
    rename(made, path);
#endif
}

// When the file that names the next library was last written; 0 if there is none.
static uint64_t dz_hot_written(const char* path) {
#if defined(_WIN32)
    WIN32_FILE_ATTRIBUTE_DATA d;
    wchar_t wide[4300];
    if (!GetFileAttributesExW(dz_hot_wide(path, wide), GetFileExInfoStandard, &d)) { return 0; }
    return ((uint64_t)d.ftLastWriteTime.dwHighDateTime << 32) | d.ftLastWriteTime.dwLowDateTime;
#else
    struct stat s;
    if (stat(path, &s) != 0) { return 0; }
#if defined(__APPLE__)
    return (uint64_t)s.st_mtimespec.tv_sec * 1000000000u + (uint64_t)s.st_mtimespec.tv_nsec + 1;
#else
    return (uint64_t)s.st_mtim.tv_sec * 1000000000u + (uint64_t)s.st_mtim.tv_nsec + 1;
#endif
#endif
}

// Whether the `dz dev` that started this has gone without a word, killed or closed with its window: it
// writes `on` twice a second, so one that stays the same for some seconds is nobody's. Nothing else
// would end the program then.
static bool dz_hot_alone(const char* on, uint64_t now) {
    static char last[64];
    static uint64_t looked;
    static int same;
    if (now - looked < 1000000000) { return false; }
    looked = now;
    char* text = dz_hot_read(on);
    const char* is = text == NULL ? "" : text;
    same = dz_hot_same(is, last) ? same + 1 : 0;
    snprintf(last, sizeof last, "%s", is);
    free(text);
    return same >= 4;
}

// The folder `dz dev` and this program share.
static const char* dz_hot_folder(void) {
#if defined(_WIN32)
    static char folder[4096];
    wchar_t wide[4096];
    const DWORD n = GetEnvironmentVariableW(L"DZ_DEV", wide, 4096);
    const bool good = n > 0 && n < 4096 && WideCharToMultiByte(CP_UTF8, 0, wide, -1, folder, sizeof folder, NULL, NULL) > 0;
    return good ? folder : NULL;
#else
    return getenv("DZ_DEV");
#endif
}

// What the program ends with to be started again, by `dz dev`, with the code it could not take.
#define DZ_HOT_AGAIN 86

// The program that runs: its newest code, its state, and what it ends with once it is told to.
static const dz_hot_code* dz_hot_now;
static void* dz_hot_state;
static uint64_t dz_hot_seen;
static int dz_hot_ended;
static char dz_hot_first[4200];

static void dz_hot_started(void) {
    fflush(stdout);
    dz_hot_say(dz_hot_folder(), "started", dz_hot_first, "");
}

static void dz_hot_parts(void) {
    const dz_program_parts parts = {dz_hot_now->start, dz_hot_now->drop, dz_hot_state};
    dz_program_is(parts);
}

// What happens between two ticks: new code goes in where there is some, and the program is told to end
// where `dz dev` says so, or has gone. Whether it goes on.
static bool dz_hot_between(void) {
    static uint64_t looked;
    // A pipe, which is what an agent reads, would keep it for thousands of lines.
    fflush(stdout);
    // Not at each tick: a program with nothing to wait for has millions a second.
    const uint64_t now = dz_native_monotonic_nanos();
    if (now - looked < 5000000) { return true; }
    looked = now;
    char next[4200], on[4200], why[4200];
    const char* folder = dz_hot_folder();
    snprintf(next, sizeof next, "%s/next", folder);
    snprintf(on, sizeof on, "%s/on", folder);
    if (dz_hot_alone(on, now)) {
        fputs("`dz dev` has gone, so the program ends\n", stderr);
        return false;
    }
    const uint64_t written = dz_hot_written(next);
    char* path = written == dz_hot_seen ? NULL : dz_hot_read(next);
    if (path == NULL) { return true; }
    dz_hot_seen = written;
    // Asked to end, or to end and be started again.
    if (dz_hot_same(path, "stop")) { return false; }
    if (dz_hot_same(path, "again")) {
        dz_hot_ended = DZ_HOT_AGAIN;
        return false;
    }
    const dz_hot_code* new = dz_hot_open(path, why, sizeof why);
    if (new == NULL) {
        dz_hot_say(folder, "refused", path, why);
        return true;
    }
    bool fits = dz_hot_fits(new, why, sizeof why);
    if (fits && dz_hot_count == DZ_HOT_MOST) {
        snprintf(why, sizeof why, "its code has been swapped %d times", DZ_HOT_MOST - 1);
        fits = false;
    }
    // What calls the events was handed to something that will not ask again.
    if (fits && (new->run == NULL) != (dz_hot_now->run == NULL)) {
        snprintf(why, sizeof why, "its events are called in another way");
        fits = false;
    }
    if (!fits) {
        dz_hot_say(folder, "again", path, why);
        dz_hot_ended = DZ_HOT_AGAIN;
        return false;
    }
    dz_hot_join(new);
    dz_hot_now = new;
    dz_hot_parts();
    dz_hot_met_count = 0;
    new->reload(dz_hot_state);
    dz_hot_say(folder, "swapped", path, "");
    return true;
}

int dz_hot_main(int argc, char** argv) {
    const char* folder = dz_hot_folder();
    char next[4200], why[4200];
    if (folder == NULL) {
        fputs("this program is run by `dz dev`\n", stderr);
        return 2;
    }
    snprintf(next, sizeof next, "%s/next", folder);
    dz_hot_seen = dz_hot_written(next);
    char* path = dz_hot_read(next);
    dz_hot_now = path == NULL ? NULL : dz_hot_open(path, why, sizeof why);
    if (dz_hot_now == NULL) {
        fprintf(stderr, "%s\n", path == NULL ? "`dz dev` named no code to run" : why);
        return 2;
    }
    snprintf(dz_hot_first, sizeof dz_hot_first, "%s", path);
    dz_process_start(argc, argv);
    dz_hot_join(dz_hot_now);
    atexit(dz_hot_statics_drop);
    // Room for the state, at its alignment, for as long as the program runs.
    const size_t align = dz_hot_now->state_align;
    char* room = (char*)calloc(1, dz_hot_now->state_size + align);
    if (room == NULL) { return 2; }
    dz_hot_state = room + (align - (uintptr_t)room % align) % align;
    int ended;
    if (dz_hot_now->run != NULL) {
        dz_hot_parts();
        ended = dz_hot_now->run();
    } else {
        ended = dz_hot_now->start(dz_hot_state);
        if (ended == 0) {
            dz_hot_started();
            while (dz_hot_now->tick != NULL && dz_hot_between()) {
                if (!dz_hot_now->tick(dz_hot_state)) { break; }
            }
            if (dz_hot_now->drop != NULL) { dz_hot_now->drop(dz_hot_state); }
        }
    }
    if (dz_hot_ended != 0) { ended = dz_hot_ended; }
    dz_end_first(ended);
    return ended;
}
#endif
