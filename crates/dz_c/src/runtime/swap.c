// New code in the place of the old, between two ticks, and the program that `dz dev` runs so (`hot.c`,
// `reshape.c`).
#if defined(DZ_SWAP)
// Whether `new` can go on from what there is, with `m` made ready to move the state where a type of it
// has changed. `why` says what is in the way if not, and what the state gains or loses if so.
static bool dz_hot_fits(const dz_hot_code* new, dz_hot_move* m, char* state, char* why, size_t room) {
    if (dz_hot_count == 0) { return true; }
    const dz_hot_code* now = dz_hot_codes[dz_hot_count - 1];
    if (!dz_hot_same(now->state, new->state)) {
        snprintf(why, room, "`start` gives another type");
        return false;
    }
    if (new->state_size > dz_hot_room || new->state_align > DZ_HOT_ALIGN) {
        snprintf(why, room, "the state has become too large for its room");
        return false;
    }
    // What code before the last made may be there still, in a thread or a closure, of a type the last has
    // no more: such a value stays as it is.
    for (size_t i = 0; i < new->type_count; i++) {
        const char* name = new->types[i].name;
        if (dz_hot_says(now, name) != NULL) { continue; }
        for (size_t c = dz_hot_count - 1; c-- > 0;) {
            const char* was = dz_hot_says(dz_hot_codes[c], name);
            if (was == NULL) { continue; }
            if (!dz_hot_same(was, new->types[i].is)) {
                dz_hot_differs(was, new->types[i].is, why, room, new->types[i].shown);
                return false;
            }
            break;
        }
    }
    for (size_t i = 0; i < new->static_count; i++) {
        const dz_hot_static* s = &new->statics[i];
        const dz_hot_static* was = NULL;
        for (size_t c = dz_hot_count; c-- > 0 && was == NULL;) { was = dz_hot_static_of(dz_hot_codes[c], s->name); }
        if (was != NULL && !dz_hot_same(was->type, s->type)) {
            snprintf(why, room, "the static `%s` has another type", dz_hot_last(s->name));
            return false;
        }
    }
    if (!dz_hot_plan(m, now, new, why, room)) { return false; }
    // One that the last code did not have is as the code before it left it.
    const dz_hot_shape* statics = dz_hot_shape_of(new, "~statics");
    for (size_t i = 0; statics != NULL && i < statics->part_count; i++) {
        const dz_hot_part* p = &statics->parts[i];
        if (dz_hot_static_of(now, p->name) != NULL) { continue; }
        for (size_t c = dz_hot_count - 1; c-- > 0;) {
            if (dz_hot_static_of(dz_hot_codes[c], p->name) == NULL) { continue; }
            for (size_t j = 0; j < new->shape_count; j++) { m->pairs[j].seen = false; }
            if (dz_hot_alike(m, dz_hot_codes[c], p->type)) { break; }
            snprintf(why, room, "the static `%s` is back, and what it holds has changed", dz_hot_last(p->name));
            return false;
        }
    }
    return dz_hot_looks_good(m, state, why, room);
}

// `new` in the place of the code there is, all of which stays loaded. A static is the one the first
// code with it made; one only `new` has is its own, built by its `statics_init`, and so is one whose type
// changed, which is moved there (`m`). A function or a table is
// the new code's where the types it is of are the same. The state's are, or `dz_hot_fits` says no; a
// thread may have others of its own, and goes on with what it started with.
static void dz_hot_join(const dz_hot_code* new, dz_hot_move* m) {
    for (size_t i = 0; i < new->static_count; i++) {
        const dz_hot_static* s = &new->statics[i];
        // The byte that says whether one is built goes with it, below.
        if (strchr(s->name, '#') != NULL) { continue; }
        const dz_hot_static* was = NULL;
        size_t c = dz_hot_count;
        while (c > 0 && was == NULL) { was = dz_hot_static_of(dz_hot_codes[--c], s->name); }
        if (was == NULL) { continue; }
        const bool moves = dz_hot_static_moves(m, s->name);
        if (!moves) { *s->at = *was->at; }
        const dz_hot_static* built = dz_hot_built_of(new, s->name);
        const dz_hot_static* was_built = dz_hot_built_of(dz_hot_codes[c], s->name);
        if (built != NULL && was_built != NULL) {
            *built->at = *was_built->at;
        } else if (built != NULL && s->held != 1) {
            // Written as a constant until now: it has its value, and is not to be built again.
            *(uint8_t*)*built->at = 2;
        } else if (was_built != NULL && moves) {
            // Nothing in it to drop any more, and what there was is not in the old one.
            *(uint8_t*)*was_built->at = 3;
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
    dz_hot_reshape_statics(m);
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
    if (same >= 4) { return true; }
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

// `reload` for all that the statics and the state hold (`reload.rs`). Whether any has one.
static bool dz_hot_reload(void) {
    if (dz_hot_now->reload == NULL) { return false; }
    dz_hot_met_count = 0;
    dz_hot_now->reload(dz_hot_state);
    return true;
}

// When a thread last looked at what `dz dev` says, whether one is at it, and whether there is something
// that waits for the main thread to come between two ticks.
static _Atomic uint64_t dz_hot_looked;
static _Atomic int dz_hot_looking;
static _Atomic int dz_hot_waits;

static bool dz_hot_looks(void) {
    int nobody = 0;
    return atomic_compare_exchange_strong(&dz_hot_looking, &nobody, 1);
}

// Whether a thread is to come back from the tick it is in, since there is something between two
// (`Program::should_return`). Any thread may ask, as often as it likes: one of them looks, two hundred
// times a second.
static bool dz_hot_calls_back(void) {
    if (atomic_load(&dz_hot_waits) != 0) { return true; }
    const uint64_t now = dz_native_monotonic_nanos();
    const uint64_t last = atomic_load(&dz_hot_looked);
    // Another may have looked after this one read the clock.
    if (now < last || now - last < 5000000 || !dz_hot_looks()) { return false; }
    atomic_store(&dz_hot_looked, now);
    fflush(stdout);
    char next[4200], on[4200];
    const char* folder = dz_hot_folder();
    snprintf(next, sizeof next, "%s/next", folder);
    snprintf(on, sizeof on, "%s/on", folder);
    const uint64_t written = dz_hot_written(next);
    const bool waits = dz_hot_alone(on, now) || (written != 0 && written != dz_hot_seen);
    if (waits) { atomic_store(&dz_hot_waits, 1); }
    atomic_store(&dz_hot_looking, 0);
    return waits;
}

static bool dz_hot_take(uint64_t now);

// What happens between two ticks: new code goes in where there is some, and the program is told to end
// where `dz dev` says so, or has gone. Whether it goes on.
static bool dz_hot_between(void) {
    // A pipe, which is what an agent reads, would keep it for thousands of lines.
    fflush(stdout);
    // Not at each tick: a program with nothing to wait for has millions a second.
    const uint64_t now = dz_native_monotonic_nanos();
    const uint64_t last = atomic_load(&dz_hot_looked);
    if (atomic_load(&dz_hot_waits) == 0 && (now < last || now - last < 5000000)) { return true; }
    // A thread that looks is done soon.
    while (!dz_hot_looks()) {
#if defined(_WIN32)
        SwitchToThread();
#else
        sched_yield();
#endif
    }
    atomic_store(&dz_hot_looked, now);
    const bool goes_on = dz_hot_take(now);
    // A thread that runs on beside the end is still to come back.
    atomic_store(&dz_hot_waits, goes_on ? 0 : 1);
    atomic_store(&dz_hot_looking, 0);
    return goes_on;
}

static bool dz_hot_take(uint64_t now) {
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
    // Asked for new code where there is none: a file that the program reads may be another, a texture,
    // which its type's `reload` reads again (T-1605). Numbered, as each is answered.
    if (strncmp(path, "reload-", 7) == 0) {
        dz_hot_say(folder, dz_hot_reload() ? "reloaded" : "nothing", path, "");
        return true;
    }
    const dz_hot_code* new = dz_hot_open(path, why, sizeof why);
    if (new == NULL) {
        dz_hot_say(folder, "refused", path, why);
        return true;
    }
    why[0] = 0;
    dz_hot_move move;
    memset(&move, 0, sizeof move);
    bool fits = dz_hot_fits(new, &move, (char*)dz_hot_state, why, sizeof why);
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
        dz_hot_move_end(&move);
        dz_hot_say(folder, "again", path, why);
        dz_hot_ended = DZ_HOT_AGAIN;
        return false;
    }
    // By the code that made it, while all is still that code's.
    dz_hot_look_at_all(&move, DZ_DROPS, (char*)dz_hot_state);
    dz_hot_join(new, &move);
    dz_hot_reshape(&move, (char*)dz_hot_state);
    dz_hot_move_end(&move);
    dz_hot_now = new;
    dz_hot_parts();
    dz_hot_reload();
    dz_hot_say(folder, "swapped", path, why);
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
    dz_hot_move none;
    memset(&none, 0, sizeof none);
    dz_hot_join(dz_hot_now, &none);
    atexit(dz_hot_statics_drop);
    dz_hot_room = dz_hot_now->state_size * 2 + 65536;
    if (dz_hot_now->state_align > DZ_HOT_ALIGN) {
        fputs("the state asks for more alignment than `dz dev` gives\n", stderr);
        return 2;
    }
    char* room = (char*)calloc(1, dz_hot_room + DZ_HOT_ALIGN);
    if (room == NULL) { return 2; }
    dz_hot_state = room + (DZ_HOT_ALIGN - (uintptr_t)room % DZ_HOT_ALIGN) % DZ_HOT_ALIGN;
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
