#if DZ_PROFILE
// The profiler's tables and its report (T-0510); `dz_rt.h` has the entry and the exit.
#if !defined(_WIN32)
#include <sys/resource.h>
#endif
_Thread_local dz_prof_thread* dz_prof_me;
/* What timing a call costs its caller, in ticks, outside the two reads of the clock: what the
   report takes out of each caller's time. Measured as the report is written, when the
   processor runs at the speed it ran the program at: measured as the program started, before
   it had raised its clock, it came out half again too high, and `json`'s functions added up
   to a fifth of the time they took. What it costs between the two reads stays in the call's
   own: measured the same way it is more than a call of real code pays, whose work the
   processor runs beside the reads, and taken out it ranked `json`'s functions further from
   where callgrind found its time. */
static uint64_t dz_prof_cost;
static dz_prof_thread* dz_prof_threads;
/* Every function timed, every line memory or a wait was charged to, and every type whose drop
   was timed, by its id, from 1. */
typedef struct dz_prof_list {
    dz_prof_site** sites; uint32_t count; uint32_t cap;
    /* The ids by what their sites say, so a generic's instances share one: open addressing, twice
       `cap`. */
    uint32_t* index;
} dz_prof_list;
static dz_prof_list dz_prof_functions;
static dz_prof_list dz_prof_lines;
static dz_prof_list dz_prof_types;
static uint64_t dz_prof_start_ticks;
static uint64_t dz_prof_start_ns;
static int dz_prof_finished;
#if defined(_WIN32)
static SRWLOCK dz_prof_mutex = SRWLOCK_INIT;
static void dz_prof_lock(void) { AcquireSRWLockExclusive(&dz_prof_mutex); }
static void dz_prof_unlock(void) { ReleaseSRWLockExclusive(&dz_prof_mutex); }
#else
static pthread_mutex_t dz_prof_mutex = PTHREAD_MUTEX_INITIALIZER;
static void dz_prof_lock(void) {
    if (pthread_mutex_lock(&dz_prof_mutex) != 0) { abort(); }
}
static void dz_prof_unlock(void) {
    if (pthread_mutex_unlock(&dz_prof_mutex) != 0) { abort(); }
}
#endif

static dz_prof_site dz_prof_cal_outer = {"", "", 1, 0};
static dz_prof_site dz_prof_cal_inner = {"", "", 2, 0};

/* Measures `dz_prof_cost`: a call timed with nothing in it, a thousand times over under one
   that is timed too, whose own time is then what those thousand cost it. The least of a few
   tries, since anything else the machine does only adds. The two are left out of the report
   by their calls set back to none, and so are the counts of whatever function asked. */
static void dz_prof_calibrate(dz_prof_thread* t) {
    enum { N = 1000 };
    uint64_t best = UINT64_MAX;
    const uint64_t timed = t->timed;
    const dz_prof_frame asked = t->depth != 0 ? t->stack[t->depth - 1] : t->outside;
    for (int round = 0; round < 8; round++) {
        dz_prof_enter(&dz_prof_cal_outer);
        for (int i = 0; i < N; i++) {
            dz_prof_enter(&dz_prof_cal_inner);
            dz_prof_exit();
        }
        dz_prof_frame* f = &t->stack[t->depth - 1];
        uint64_t own = dz_prof_ticks() - f->start - f->child;
        dz_prof_exit();
        if (own < best) {
            best = own;
        }
    }
    memset(&t->slots[dz_prof_cal_outer.id], 0, sizeof t->slots[0]);
    memset(&t->slots[dz_prof_cal_inner.id], 0, sizeof t->slots[0]);
    dz_prof_cost = best / N;
    t->timed = timed;
    dz_prof_frame* asker = t->depth != 0 ? &t->stack[t->depth - 1] : &t->outside;
    asker->below = asked.below;
    asker->direct = asked.direct;
}

static bool dz_prof_registered;

dz_prof_thread* dz_prof_thread_start(void) {
    dz_prof_thread* t = (dz_prof_thread*)calloc(1, sizeof *t);
    if (t == NULL) { abort(); }
    dz_prof_lock();
    bool first = dz_prof_threads == NULL;
    if (first && !dz_prof_registered) {
        /* A library's, which has no `main` of Dazzle's to call `dz_prof_begin`. */
        dz_prof_registered = true;
        atexit(&dz_prof_finish);
    }
    t->next = dz_prof_threads;
    dz_prof_threads = t;
    dz_prof_unlock();
    dz_prof_me = t;
    if (first) {
        dz_prof_start_ns = dz_native_monotonic_nanos();
        dz_prof_start_ticks = dz_prof_ticks();
    }
    return t;
}

/* Where in the index the id of a site saying what `site` does is, or would go. Locked. */
static uint32_t* dz_prof_list_at(dz_prof_list* list, const dz_prof_site* site) {
    uint32_t hash = 2166136261u ^ site->line;
    for (const char* c = site->name; *c != 0; c++) { hash = (hash ^ (uint8_t)*c) * 16777619u; }
    for (const char* c = site->file; *c != 0; c++) { hash = (hash ^ (uint8_t)*c) * 16777619u; }
    uint32_t i = hash % (list->cap * 2);
    while (list->index[i] != 0) {
        const dz_prof_site* s = list->sites[list->index[i]];
        if (s->line == site->line && strcmp(s->name, site->name) == 0 && strcmp(s->file, site->file) == 0) {
            break;
        }
        i = (i + 1) % (list->cap * 2);
    }
    return &list->index[i];
}

/* The id of a site saying what `site` does, 0 when there is none. Locked. */
static uint32_t dz_prof_list_find(dz_prof_list* list, const dz_prof_site* site) {
    return list->cap == 0 ? 0 : *dz_prof_list_at(list, site);
}

/* Gives `site` its id, that of the one saying the same if there is one. Locked. */
static uint32_t dz_prof_list_put(dz_prof_list* list, dz_prof_site* site) {
    if (list->count + 1 >= list->cap) {
        uint32_t cap = list->cap ? list->cap * 2 : 1024;
        dz_prof_site** sites = (dz_prof_site**)realloc(list->sites, cap * sizeof *sites);
        uint32_t* index = (uint32_t*)calloc((size_t)cap * 2, sizeof *index);
        if (sites == NULL || index == NULL) { abort(); }
        free(list->index);
        list->sites = sites;
        list->index = index;
        list->cap = cap;
        for (uint32_t id = 1; id <= list->count; id++) {
            *dz_prof_list_at(list, list->sites[id]) = id;
        }
    }
    uint32_t* at = dz_prof_list_at(list, site);
    if (*at == 0) {
        list->count += 1;
        list->sites[list->count] = site;
        *at = list->count;
    }
    *(volatile uint32_t*)&site->id = *at;
    return *at;
}

static uint32_t dz_prof_list_add(dz_prof_list* list, dz_prof_site* site) {
    dz_prof_lock();
    uint32_t id = site->id != 0 ? site->id : dz_prof_list_put(list, site);
    dz_prof_unlock();
    return id;
}

/* The program's threads in the order they were started, `main`'s the first; 0 is a thread the
   program did not start, a C library's. */
static _Thread_local uint32_t dz_prof_number;
static uint32_t dz_prof_numbered = 1;

/* First in `main`, before the program's statics are dropped at exit, so the report is written
   after they are, and what is still held then is what nothing dropped. */
void dz_prof_begin(void) {
    dz_prof_number = 1;
    dz_prof_registered = true;
    atexit(&dz_prof_finish);
    (void)dz_prof_thread_start();
}

uint32_t dz_prof_register(dz_prof_site* site) {
    return dz_prof_list_add(&dz_prof_functions, site);
}

void dz_prof_grow(dz_prof_thread* t, uint32_t id) {
    uint32_t cap = t->cap ? t->cap : 256;
    while (cap <= id) { cap *= 2; }
    /* Locked, as another thread may be adding this one's table up (T-0512). */
    dz_prof_lock();
    dz_prof_slot* slots = (dz_prof_slot*)realloc(t->slots, cap * sizeof *slots);
    if (slots == NULL) { abort(); }
    memset(slots + t->cap, 0, (size_t)(cap - t->cap) * sizeof *slots);
    t->slots = slots;
    t->cap = cap;
    dz_prof_unlock();
}

void dz_prof_grow_stack(dz_prof_thread* t) {
    uint32_t cap = t->stack_cap ? t->stack_cap * 2 : 256;
    dz_prof_frame* stack = (dz_prof_frame*)realloc(t->stack, cap * sizeof *stack);
    if (stack == NULL) { abort(); }
    t->stack = stack;
    t->stack_cap = cap;
}

/* By its name: a type may have two functions that drop it, one asking its table which type it
   is and one not, and one inside the other is one drop's time, not two. */
uint32_t dz_prof_drop_register(dz_prof_site* type) {
    return dz_prof_list_add(&dz_prof_types, type);
}

/* Room for the drops of type `id`, and for one more under way. */
void dz_prof_drop_grow(dz_prof_thread* t, uint32_t id) {
    if (id >= t->drop_cap) {
        uint32_t cap = t->drop_cap ? t->drop_cap : 32;
        while (cap <= id) { cap *= 2; }
        dz_prof_lock(); /* as in `dz_prof_grow` */
        dz_prof_slot* slots = (dz_prof_slot*)realloc(t->drop_slots, cap * sizeof *slots);
        if (slots == NULL) { abort(); }
        memset(slots + t->drop_cap, 0, (size_t)(cap - t->drop_cap) * sizeof *slots);
        t->drop_slots = slots;
        t->drop_cap = cap;
        dz_prof_unlock();
    }
    if (t->drop_depth == t->drop_stack_cap) {
        uint32_t cap = t->drop_stack_cap ? t->drop_stack_cap * 2 : 32;
        dz_prof_drop* stack = (dz_prof_drop*)realloc(t->drop_stack, cap * sizeof *stack);
        if (stack == NULL) { abort(); }
        t->drop_stack = stack;
        t->drop_stack_cap = cap;
    }
}

/* Memory (T-0511). What `std` allocates is charged to the line of the program it is at,
   `dz_prof_at`. Each thread counts into a table of its own, in pages that never move, since
   the thread that finds a peak adds up every thread's while they run. */
enum { DZ_PROF_PAGE = 128, DZ_PROF_PAGES = 512 };
/* One thread writes them and any may read them. `held` is the bytes allocated at the line less
   those freed, on this thread, so it may be below 0 where one thread frees what another
   allocated, and only the sum over the threads means anything. */
typedef struct dz_prof_line {
    _Atomic uint64_t heap_count; _Atomic uint64_t heap_bytes;
    _Atomic uint64_t region_count; _Atomic uint64_t region_bytes;
    _Atomic int64_t held;
} dz_prof_line;
/* One more on a counter this thread alone writes: no locked instruction. */
static void dz_prof_add(_Atomic uint64_t* n, uint64_t by) {
    atomic_store_explicit(n, atomic_load_explicit(n, memory_order_relaxed) + by, memory_order_relaxed);
}
/* The program's zones of one name on this thread (T-0512). `key` is the name's text where the
   program wrote it, so finding it again compares an address. */
typedef struct dz_prof_zone {
    const char* key; size_t len; uint32_t id;
    /* Their time, and the timed calls made in it, whose cost is left out of it when it is read:
       what a call costs is not known yet. The same of the longest. */
    _Atomic uint64_t count; _Atomic uint64_t total; _Atomic uint64_t calls;
    _Atomic uint64_t most; _Atomic uint64_t most_calls;
    struct dz_prof_zone* next;
} dz_prof_zone;
/* The regions opened at one place on this thread: how many held memory, the most one held,
   and what those open now hold of the region stack. */
typedef struct dz_prof_regions {
    size_t site; _Atomic uint64_t opened; _Atomic uint64_t most; _Atomic int64_t held;
    struct dz_prof_regions* next;
} dz_prof_regions;
/* What a thread waited for at a line (T-0515), one of these for each kind of thing: how many
   times it took or asked for one, how many of them it had to wait, and for how long. */
enum {
    DZ_PROF_MUTEX, DZ_PROF_ONCE, DZ_PROF_CHANNEL, DZ_PROF_REGION, DZ_PROF_RECEIVE,
    DZ_PROF_PARALLEL, DZ_PROF_WAITS
};
typedef struct dz_prof_wait { uint64_t times; uint64_t waited; uint64_t ticks; uint64_t longest; } dz_prof_wait;
typedef struct dz_prof_table {
    _Atomic(dz_prof_line*) pages[DZ_PROF_PAGES];
    /* Each `DZ_PROF_WAITS` for each line of a page. */
    _Atomic(dz_prof_wait*) waits[DZ_PROF_PAGES];
    uint32_t number;
    uint32_t pad;
    _Atomic(dz_prof_regions*) regions;
    _Atomic(dz_prof_zone*) zones;
    /* The sum of its lines' counts, which a running program reads often. */
    dz_prof_line all;
    /* This thread's own way to one of `regions`, by its site: open addressing. */
    dz_prof_regions** index;
    size_t index_cap; size_t index_used;
    struct dz_prof_table* next;
} dz_prof_table;
_Thread_local dz_prof_site* dz_prof_at;
static _Thread_local dz_prof_table* dz_prof_my_table;
static _Atomic(dz_prof_table*) dz_prof_tables;
static dz_prof_region* dz_prof_known_regions;
static uint32_t dz_prof_region_count;
/* What the program holds now, and the most it held. */
static _Atomic int64_t dz_prof_held;
static _Atomic int64_t dz_prof_most_held;
/* What it held when the lines were last added up, a hundredth more than which is worth adding
   them up again, and whether that much has been held since. The adding is done as memory is
   about to be freed, when what is held is at its highest since the last. So a program whose
   memory climbs to its peak adds them up a few thousand times at most, and the lines are
   those of a moment within a hundredth of the peak. */
static _Atomic int64_t dz_prof_peak_limit;
static _Atomic int dz_prof_peak_passed;
static int64_t dz_prof_peak_held;
static int64_t* dz_prof_peak_lines;
static uint32_t dz_prof_peak_cap;
typedef struct dz_prof_peak_region { size_t site; int64_t held; } dz_prof_peak_region;
static dz_prof_peak_region* dz_prof_peak_regions;
static size_t dz_prof_peak_region_count;
static size_t dz_prof_peak_region_cap;

static dz_prof_table* dz_prof_table_start(void) {
    dz_prof_table* t = (dz_prof_table*)calloc(1, sizeof *t);
    if (t == NULL) { abort(); }
    t->number = dz_prof_number;
    dz_prof_lock();
    t->next = atomic_load(&dz_prof_tables);
    atomic_store(&dz_prof_tables, t);
    dz_prof_unlock();
    dz_prof_my_table = t;
    return t;
}

/* The id of the line this thread is at; 0 is none, or one past the tables' room. */
static uint32_t dz_prof_line_here(void) {
    dz_prof_site* at = dz_prof_at;
    if (at == NULL) {
        return 0;
    }
    uint32_t id = *(volatile uint32_t*)&at->id;
    if (id == 0) {
        id = dz_prof_list_add(&dz_prof_lines, at);
    }
    return id < DZ_PROF_PAGE * DZ_PROF_PAGES ? id : 0;
}

/* This thread's counts for a line. */
static dz_prof_line* dz_prof_line_of(uint32_t id) {
    dz_prof_table* t = dz_prof_my_table != NULL ? dz_prof_my_table : dz_prof_table_start();
    dz_prof_line* page = atomic_load_explicit(&t->pages[id / DZ_PROF_PAGE], memory_order_relaxed);
    if (page == NULL) {
        page = (dz_prof_line*)calloc(DZ_PROF_PAGE, sizeof *page);
        if (page == NULL) { abort(); }
        atomic_store_explicit(&t->pages[id / DZ_PROF_PAGE], page, memory_order_release);
    }
    return &page[id % DZ_PROF_PAGE];
}

/* What each line and each region held, added up over the threads, now. */
static void dz_prof_note_peak(void) {
    dz_prof_lock();
    if (dz_prof_lines.count + 1 > dz_prof_peak_cap) {
        uint32_t cap = dz_prof_lines.cap ? dz_prof_lines.cap : 1024;
        int64_t* lines = (int64_t*)realloc(dz_prof_peak_lines, cap * sizeof *lines);
        if (lines == NULL) { abort(); }
        dz_prof_peak_lines = lines;
        dz_prof_peak_cap = cap;
    }
    memset(dz_prof_peak_lines, 0, dz_prof_peak_cap * sizeof *dz_prof_peak_lines);
    dz_prof_peak_region_count = 0;
    dz_prof_peak_held = 0;
    for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
        for (uint32_t p = 0; p < DZ_PROF_PAGES && p * DZ_PROF_PAGE <= dz_prof_lines.count; p++) {
            dz_prof_line* page = atomic_load_explicit(&t->pages[p], memory_order_acquire);
            for (uint32_t i = 0; page != NULL && i < DZ_PROF_PAGE && p * DZ_PROF_PAGE + i <= dz_prof_lines.count; i++) {
                int64_t held = atomic_load_explicit(&page[i].held, memory_order_relaxed);
                dz_prof_peak_lines[p * DZ_PROF_PAGE + i] += held;
                dz_prof_peak_held += held;
            }
        }
        for (dz_prof_regions* r = atomic_load(&t->regions); r != NULL; r = r->next) {
            int64_t held = atomic_load_explicit(&r->held, memory_order_relaxed);
            if (held == 0) {
                continue;
            }
            if (dz_prof_peak_region_count == dz_prof_peak_region_cap) {
                size_t cap = dz_prof_peak_region_cap ? dz_prof_peak_region_cap * 2 : 64;
                dz_prof_peak_region* regions = (dz_prof_peak_region*)realloc(dz_prof_peak_regions, cap * sizeof *regions);
                if (regions == NULL) { abort(); }
                dz_prof_peak_regions = regions;
                dz_prof_peak_region_cap = cap;
            }
            dz_prof_peak_regions[dz_prof_peak_region_count].site = r->site;
            dz_prof_peak_regions[dz_prof_peak_region_count].held = held;
            dz_prof_peak_region_count++;
            dz_prof_peak_held += held;
        }
    }
    atomic_store(&dz_prof_peak_limit, dz_prof_peak_held + dz_prof_peak_held / 100);
    atomic_store(&dz_prof_peak_passed, 0);
    dz_prof_unlock();
}

/* The program holds `bytes` more than it did, or less. */
static void dz_prof_hold(int64_t bytes) {
    int64_t held = atomic_fetch_add_explicit(&dz_prof_held, bytes, memory_order_relaxed) + bytes;
    if (bytes <= 0) {
        return;
    }
    int64_t most = atomic_load_explicit(&dz_prof_most_held, memory_order_relaxed);
    while (held > most && !atomic_compare_exchange_weak(&dz_prof_most_held, &most, held)) {
    }
    if (held > atomic_load_explicit(&dz_prof_peak_limit, memory_order_relaxed)
        && atomic_load_explicit(&dz_prof_peak_passed, memory_order_relaxed) == 0) {
        atomic_store(&dz_prof_peak_passed, 1);
    }
}

/* Before memory is freed: see `dz_prof_peak_limit`. */
static void dz_prof_before_less(void) {
    if (atomic_load_explicit(&dz_prof_peak_passed, memory_order_relaxed) != 0) {
        dz_prof_note_peak();
    }
}

/* An allocation of `bytes` at the line this thread is at, on the heap or in a region. */
void dz_native_profile_count(bool region, size_t bytes) {
    dz_prof_line* line = dz_prof_line_of(dz_prof_line_here());
    dz_prof_line* all = &dz_prof_my_table->all;
    if (region) {
        dz_prof_add(&line->region_count, 1);
        dz_prof_add(&line->region_bytes, bytes);
        dz_prof_add(&all->region_count, 1);
        dz_prof_add(&all->region_bytes, bytes);
    } else {
        dz_prof_add(&line->heap_count, 1);
        dz_prof_add(&line->heap_bytes, bytes);
        dz_prof_add(&all->heap_count, 1);
        dz_prof_add(&all->heap_bytes, bytes);
    }
}

/* Before each block of the C heap `std` takes: how big it is, and the line it is charged to,
   which may be freed anywhere. Sixteen bytes, so what follows keeps `malloc`'s alignment. */
typedef struct dz_prof_block { uint64_t size; uint32_t line; uint32_t pad; } dz_prof_block;

static uint8_t* dz_prof_block_made(dz_prof_block* b, size_t size) {
    b->size = size;
    b->line = dz_prof_line_here();
    b->pad = 0;
    atomic_fetch_add_explicit(&dz_prof_line_of(b->line)->held, (int64_t)size, memory_order_relaxed);
    dz_prof_hold((int64_t)size);
    return (uint8_t*)(b + 1);
}

uint8_t* dz_native_profile_malloc(size_t size) {
    dz_prof_block* b = (dz_prof_block*)malloc(sizeof *b + size);
    return b == NULL ? NULL : dz_prof_block_made(b, size);
}

uint8_t* dz_native_profile_realloc(uint8_t* p, size_t size) {
    dz_prof_before_less();
    dz_prof_block* b = (dz_prof_block*)(void*)p - 1;
    uint32_t line = b->line;
    int64_t had = (int64_t)b->size;
    b = (dz_prof_block*)realloc(b, sizeof *b + size);
    if (b == NULL) {
        return NULL;
    }
    atomic_fetch_sub_explicit(&dz_prof_line_of(line)->held, had, memory_order_relaxed);
    dz_prof_hold(-had);
    return dz_prof_block_made(b, size);
}

void dz_native_profile_free(uint8_t* p) {
    if (p == NULL) {
        return;
    }
    dz_prof_before_less();
    dz_prof_block* b = (dz_prof_block*)(void*)p - 1;
    atomic_fetch_sub_explicit(&dz_prof_line_of(b->line)->held, (int64_t)b->size, memory_order_relaxed);
    dz_prof_hold(-(int64_t)b->size);
    free(b);
}

void dz_prof_region_known(dz_prof_region* region) {
    dz_prof_lock();
    if (region->at.id == 0) {
        region->next = dz_prof_known_regions;
        dz_prof_known_regions = region;
        *(volatile uint32_t*)&region->at.id = ++dz_prof_region_count;
    }
    dz_prof_unlock();
}

/* The slot of this thread's index that holds the regions of `site`, or the empty one where they
   would go. */
static dz_prof_regions** dz_prof_region_slot(dz_prof_table* t, size_t site) {
    size_t i = site % t->index_cap;
    while (t->index[i] != NULL && t->index[i]->site != site) {
        i = (i + 1) % t->index_cap;
    }
    return &t->index[i];
}

static dz_prof_regions* dz_prof_regions_of(size_t site) {
    dz_prof_table* t = dz_prof_my_table != NULL ? dz_prof_my_table : dz_prof_table_start();
    if ((t->index_used + 1) * 2 > t->index_cap) {
        dz_prof_regions** old = t->index;
        t->index_cap = t->index_cap ? t->index_cap * 2 : 64;
        t->index = (dz_prof_regions**)calloc(t->index_cap, sizeof *t->index);
        if (t->index == NULL) { abort(); }
        for (dz_prof_regions* r = atomic_load(&t->regions); r != NULL; r = r->next) {
            *dz_prof_region_slot(t, r->site) = r;
        }
        free(old);
    }
    dz_prof_regions** slot = dz_prof_region_slot(t, site);
    if (*slot == NULL) {
        dz_prof_regions* r = (dz_prof_regions*)calloc(1, sizeof *r);
        if (r == NULL) { abort(); }
        r->site = site;
        r->next = atomic_load(&t->regions);
        atomic_store(&t->regions, r);
        *slot = r;
        t->index_used++;
    }
    return *slot;
}

/* A region opened at `site` held `before` bytes and holds `now`. `stack` is how many more of
   them are the region stack's; the rest are the C heap's, charged as they were taken. */
void dz_native_profile_region(size_t site, size_t before, size_t now, int64_t stack) {
    if (stack < 0) {
        dz_prof_before_less();
    }
    dz_prof_regions* r = dz_prof_regions_of(site);
    if (before == 0 && now != 0) {
        dz_prof_add(&r->opened, 1);
    }
    if (now > atomic_load_explicit(&r->most, memory_order_relaxed)) {
        atomic_store_explicit(&r->most, now, memory_order_relaxed);
    }
    atomic_fetch_add_explicit(&r->held, stack, memory_order_relaxed);
    dz_prof_hold(stack);
}

/* Waits (T-0515), charged to the line the thread is at, as memory is. */

static dz_prof_wait* dz_prof_wait_of(uint32_t line, uint32_t kind) {
    dz_prof_table* t = dz_prof_my_table != NULL ? dz_prof_my_table : dz_prof_table_start();
    dz_prof_wait* page = atomic_load_explicit(&t->waits[line / DZ_PROF_PAGE], memory_order_relaxed);
    if (page == NULL) {
        page = (dz_prof_wait*)calloc((size_t)DZ_PROF_PAGE * DZ_PROF_WAITS, sizeof *page);
        if (page == NULL) { abort(); }
        atomic_store_explicit(&t->waits[line / DZ_PROF_PAGE], page, memory_order_release);
    }
    return &page[line % DZ_PROF_PAGE * DZ_PROF_WAITS + kind];
}

static void dz_prof_waited(dz_prof_wait* w, uint64_t ticks) {
    w->waited++;
    w->ticks += ticks;
    if (ticks > w->longest) {
        w->longest = ticks;
    }
}

/* `mutex_lock`, for a lock of `kind`. One nobody holds is taken at the first try, and only
   counted: the clock is read by a thread that has to wait. */
static bool dz_prof_take(size_t* state, uint32_t kind) {
    dz_prof_wait* w = dz_prof_wait_of(dz_prof_line_here(), kind);
    w->times++;
#if defined(_WIN32)
    if (TryAcquireSRWLockExclusive((PSRWLOCK)(void*)state)) {
        return false;
    }
#else
    uint32_t free_word = 0;
    if (atomic_compare_exchange_strong_explicit((_Atomic uint32_t*)(void*)state, &free_word, 1,
                                                memory_order_acquire, memory_order_relaxed)) {
        return false;
    }
#endif
    const uint64_t since = dz_prof_ticks();
    dz_native_mutex_lock(state);
    dz_prof_waited(w, dz_prof_ticks() - since);
    return true;
}

/* Called for `mutex_lock` by whose lock it is (`Lower::timed_wait`). */
void dz_native_profile_lock_mutex(size_t* state) { dz_prof_take(state, DZ_PROF_MUTEX); }
void dz_native_profile_lock_once(size_t* state) { dz_prof_take(state, DZ_PROF_ONCE); }
void dz_native_profile_lock_channel(size_t* state) { dz_prof_take(state, DZ_PROF_CHANNEL); }
/* A shared region's, which asks whether it waited. */
bool dz_native_profile_lock_region(size_t* state) { return dz_prof_take(state, DZ_PROF_REGION); }

/* `signal_wait`: a receiver whose queue is empty. */
void dz_native_profile_signal_wait(size_t* signal, size_t* lock) {
    dz_prof_wait* w = dz_prof_wait_of(dz_prof_line_here(), DZ_PROF_RECEIVE);
    w->times++;
    const uint64_t since = dz_prof_ticks();
    dz_native_signal_wait(signal, lock);
    dz_prof_waited(w, dz_prof_ticks() - since);
}

/* The end of a `parallel` block or loop at line `at`, whose thread had run all it could, and
   then, if it `waited`, waited for the workers that had not finished theirs. */
static void dz_prof_block_waited(dz_prof_site* at, bool waited, uint64_t ticks) {
    dz_prof_site* const now = dz_prof_at;
    dz_prof_at = at;
    dz_prof_wait* w = dz_prof_wait_of(dz_prof_line_here(), DZ_PROF_PARALLEL);
    dz_prof_at = now;
    w->times++;
    if (waited) {
        dz_prof_waited(w, ticks);
    }
}

/* Threads (T-0515): each `spawn` and each worker of `parallel`'s pool, by the line that had it
   started. In ticks: asked for, made (the starter goes on), begun (at the first of the
   program's code), ended, and the join asked for and done; 0 is not yet. The thread itself
   writes `began` and `ended`. */
typedef struct dz_prof_started {
    void (*entry)(uint8_t*);
    uint8_t* context;
    dz_prof_site* at;
    size_t handle;
    uint64_t asked; uint64_t made;
    _Atomic uint64_t began; _Atomic uint64_t ended;
    uint64_t join; uint64_t joined;
    uint32_t number;
    bool worker;
    bool told;
    struct dz_prof_started* next;
    /* Among those not joined nor let go yet, so whose handle no other thread has. */
    struct dz_prof_started* next_unjoined;
} dz_prof_started;
static dz_prof_started* dz_prof_first_started;
static dz_prof_started* dz_prof_last_started;
static dz_prof_started* dz_prof_unjoined;

static void dz_prof_thread_entry(uint8_t* raw) {
    dz_prof_started* s = (dz_prof_started*)(void*)raw;
    dz_prof_number = s->number;
    atomic_store(&s->began, dz_prof_ticks());
    s->entry(s->context);
    /* Its `#[thread_local]` statics are its own work, not its joiner's wait. */
    dz_thread_statics_finish();
    atomic_store(&s->ended, dz_prof_ticks());
}

static size_t dz_prof_thread_begin(void (*entry)(uint8_t*), uint8_t* context, bool spawned) {
    dz_prof_started* s = (dz_prof_started*)calloc(1, sizeof *s);
    if (s == NULL) { return 0; }
    s->entry = entry;
    s->context = context;
    s->worker = !spawned;
    s->at = dz_prof_at;
    dz_prof_lock();
    s->number = ++dz_prof_numbered;
    dz_prof_unlock();
    s->asked = dz_prof_ticks();
    const size_t handle = dz_thread_begin(&dz_prof_thread_entry, (uint8_t*)s, spawned);
    s->made = dz_prof_ticks();
    if (handle == 0) {
        free(s);
        return 0;
    }
    s->handle = handle;
    dz_prof_lock();
    if (dz_prof_last_started != NULL) {
        dz_prof_last_started->next = s;
    } else {
        dz_prof_first_started = s;
    }
    dz_prof_last_started = s;
    s->next_unjoined = dz_prof_unjoined;
    dz_prof_unjoined = s;
    dz_prof_unlock();
    return handle;
}

/* The thread of `handle`, about to be joined or let go on by itself. */
static dz_prof_started* dz_prof_let_go(size_t handle, bool joining) {
    dz_prof_lock();
    dz_prof_started** link = &dz_prof_unjoined;
    while (*link != NULL && (*link)->handle != handle) { link = &(*link)->next_unjoined; }
    dz_prof_started* s = *link;
    if (s != NULL) {
        *link = s->next_unjoined;
    }
    dz_prof_unlock();
    if (s != NULL && joining) {
        s->join = dz_prof_ticks();
    }
    return s;
}

static void dz_prof_joined(dz_prof_started* thread) {
    if (thread != NULL) {
        thread->joined = dz_prof_ticks();
    }
}

#if defined(_WIN32)
// `psapi.h`'s `PROCESS_MEMORY_COUNTERS` and kernel32's own export of the call, so no import
// library is linked for it: every Windows since 7 has it.
typedef struct {
    DWORD cb; DWORD PageFaultCount; SIZE_T PeakWorkingSetSize; SIZE_T WorkingSetSize;
    SIZE_T QuotaPeakPagedPoolUsage; SIZE_T QuotaPagedPoolUsage; SIZE_T QuotaPeakNonPagedPoolUsage;
    SIZE_T QuotaNonPagedPoolUsage; SIZE_T PagefileUsage; SIZE_T PeakPagefileUsage;
} dz_prof_memory_counters;
__declspec(dllimport) BOOL WINAPI K32GetProcessMemoryInfo(HANDLE process, dz_prof_memory_counters* counters, DWORD size);
#endif

static void dz_prof_memory(uint64_t* peak_kib, uint64_t* faults) {
    *peak_kib = 0;
    *faults = 0;
#if defined(_WIN32)
    dz_prof_memory_counters c;
    memset(&c, 0, sizeof c);
    c.cb = sizeof c;
    if (K32GetProcessMemoryInfo(GetCurrentProcess(), &c, sizeof c)) {
        *peak_kib = (uint64_t)c.PeakWorkingSetSize / 1024;
        *faults = c.PageFaultCount;
    }
#else
    struct rusage u;
    if (getrusage(RUSAGE_SELF, &u) == 0) {
#if defined(__APPLE__)
        *peak_kib = (uint64_t)u.ru_maxrss / 1024;
#else
        *peak_kib = (uint64_t)u.ru_maxrss;
#endif
        *faults = (uint64_t)u.ru_minflt + (uint64_t)u.ru_majflt;
    }
#if defined(__linux__)
    /* Linux keeps `ru_maxrss` across `exec`, so a program `dz run` started reported `dz`'s
       own peak; the process's own high-water mark is `VmHWM`. */
    FILE* status = fopen("/proc/self/status", "r");
    if (status != NULL) {
        char line[256];
        while (fgets(line, sizeof line, status) != NULL) {
            unsigned long long kib;
            if (sscanf(line, "VmHWM: %llu kB", &kib) == 1) {
                *peak_kib = kib;
                break;
            }
        }
        fclose(status);
    }
#endif
#endif
}

static void dz_prof_json_string(FILE* f, const char* s) {
    fputc('"', f);
    for (; s && *s; s++) {
        if ((unsigned char)*s < 0x20) {
            fprintf(f, "\\u%04x", (unsigned)(unsigned char)*s);
            continue;
        }
        if (*s == '"' || *s == '\\') {
            fputc('\\', f);
        }
        fputc(*s, f);
    }
    fputc('"', f);
}

/* The report's file, and its path for a message: `DZ_PROFILE_OUT` when it is set, else where
   the build put it. On Windows through what the environment and file natives use, UTF-16 and
   `_wfsopen`: MSVC's runtime deprecates `getenv` and `fopen`, a warning in generated code
   (invariant 7), and a path outside ASCII opens. */
#if defined(_WIN32)
static const char* dz_prof_path(void) {
    struct opt_str env = dz_native_process_env(dz_str_of("DZ_PROFILE_OUT", 14));
    return env.has && env.value.len != 0 ? (const char*)env.value.ptr : DZ_PROFILE_PATH;
}
static FILE* dz_prof_open(const char* path) {
    DZ_WITH_WPATH(dz_str_of(path, strlen(path)), L"", w);
    FILE* f = _wfsopen(w, L"wb", _SH_DENYNO);
    DZ_WPATH_DONE(w);
    return f;
}
#else
static const char* dz_prof_path(void) {
    const char* path = getenv("DZ_PROFILE_OUT");
    return path != NULL && path[0] != '\0' ? path : DZ_PROFILE_PATH;
}
static FILE* dz_prof_open(const char* path) { return fopen(path, "wb"); }
#endif

/* What a running program reads (T-0512): the tables' sums over the threads, row by row. A row's
   id is the function's, line's, zone's or type's, from 1, or the region's; 0 of the lines is no
   line of the program. In a function's row are the calls that have returned. */
enum { DZ_PROF_FUNCTIONS, DZ_PROF_LINES, DZ_PROF_REGIONS, DZ_PROF_ZONES, DZ_PROF_DROPS };
typedef struct dz_prof_sum {
    dz_prof_site at; uint64_t calls; uint64_t own; uint64_t total; uint64_t most;
    uint64_t heap_count; uint64_t heap_bytes; uint64_t region_count; uint64_t region_bytes;
    int64_t held; size_t site;
} dz_prof_sum;
static dz_prof_list dz_prof_zone_names;

static double dz_prof_ns_per_tick(void) {
    uint64_t ticks = dz_prof_ticks() - dz_prof_start_ticks;
    uint64_t wall = dz_native_monotonic_nanos() - dz_prof_start_ns;
    return ticks != 0 ? (double)wall / (double)ticks : 1.0;
}

static uint32_t dz_prof_row_count(uint32_t table) {
    switch (table) {
    case DZ_PROF_FUNCTIONS: return dz_prof_functions.count;
    case DZ_PROF_LINES:
        return dz_prof_lines.count < DZ_PROF_PAGE * DZ_PROF_PAGES ? dz_prof_lines.count : DZ_PROF_PAGE * DZ_PROF_PAGES - 1;
    case DZ_PROF_REGIONS: return dz_prof_region_count;
    case DZ_PROF_DROPS: return dz_prof_types.count;
    default: return dz_prof_zone_names.count;
    }
}

/* Row `id` of a table, its times in clock ticks. Under the profiler's lock. */
static dz_prof_sum dz_prof_row_sum(uint32_t table, uint32_t id) {
    dz_prof_sum sum;
    memset(&sum, 0, sizeof sum);
    sum.at.name = "";
    sum.at.file = "";
    if (table == DZ_PROF_FUNCTIONS || table == DZ_PROF_DROPS) {
        const bool drops = table == DZ_PROF_DROPS;
        const dz_prof_list* list = drops ? &dz_prof_types : &dz_prof_functions;
        if (id == 0 || list->sites[id] == &dz_prof_cal_outer || list->sites[id] == &dz_prof_cal_inner) {
            return sum;
        }
        sum.at = *list->sites[id];
        double own = 0.0;
        double total = 0.0;
        for (dz_prof_thread* t = dz_prof_threads; t != NULL; t = t->next) {
            if (id < (drops ? t->drop_cap : t->cap)) {
                /* Its thread may be writing it: each number is read whole, one a moment newer
                   than another at worst. */
                volatile dz_prof_slot* slot = drops ? &t->drop_slots[id] : &t->slots[id];
                sum.calls += slot->calls;
                own += (double)slot->self - (double)slot->child_calls * (double)dz_prof_cost;
                total += (double)slot->total - (double)slot->below_calls * (double)dz_prof_cost;
            }
        }
        sum.own = own > 0.0 ? (uint64_t)own : 0;
        sum.total = total > 0.0 ? (uint64_t)total : 0;
        return sum;
    }
    if (table == DZ_PROF_ZONES) {
        sum.at = *dz_prof_zone_names.sites[id];
    } else if (table == DZ_PROF_LINES && id != 0) {
        sum.at = *dz_prof_lines.sites[id];
    } else if (table == DZ_PROF_REGIONS) {
        for (dz_prof_region* r = dz_prof_known_regions; r != NULL; r = r->next) {
            if (r->at.id == id) {
                sum.at = r->at;
                sum.site = r->site;
            }
        }
    }
    for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
        if (table == DZ_PROF_LINES) {
            dz_prof_line* page = atomic_load_explicit(&t->pages[id / DZ_PROF_PAGE], memory_order_acquire);
            if (page != NULL) {
                dz_prof_line* l = &page[id % DZ_PROF_PAGE];
                sum.heap_count += atomic_load_explicit(&l->heap_count, memory_order_relaxed);
                sum.heap_bytes += atomic_load_explicit(&l->heap_bytes, memory_order_relaxed);
                sum.region_count += atomic_load_explicit(&l->region_count, memory_order_relaxed);
                sum.region_bytes += atomic_load_explicit(&l->region_bytes, memory_order_relaxed);
                sum.held += atomic_load_explicit(&l->held, memory_order_relaxed);
            }
        } else if (table == DZ_PROF_REGIONS) {
            for (dz_prof_regions* r = atomic_load(&t->regions); r != NULL; r = r->next) {
                if (r->site == sum.site) {
                    uint64_t most = atomic_load_explicit(&r->most, memory_order_relaxed);
                    sum.calls += atomic_load_explicit(&r->opened, memory_order_relaxed);
                    sum.most = most > sum.most ? most : sum.most;
                }
            }
        } else {
            for (dz_prof_zone* z = atomic_load(&t->zones); z != NULL; z = z->next) {
                if (z->id == id) {
                    uint64_t total = atomic_load_explicit(&z->total, memory_order_relaxed);
                    uint64_t cost = atomic_load_explicit(&z->calls, memory_order_relaxed) * dz_prof_cost;
                    uint64_t most = atomic_load_explicit(&z->most, memory_order_relaxed);
                    uint64_t most_cost = atomic_load_explicit(&z->most_calls, memory_order_relaxed) * dz_prof_cost;
                    most = most > most_cost ? most - most_cost : 0;
                    sum.calls += atomic_load_explicit(&z->count, memory_order_relaxed);
                    sum.total += total > cost ? total - cost : 0;
                    sum.most = most > sum.most ? most : sum.most;
                }
            }
        }
    }
    return sum;
}

void dz_native_profile_totals(int64_t* out) {
    memset(out, 0, 7 * sizeof *out);
    dz_prof_lock();
    out[0] = (int64_t)(dz_native_monotonic_nanos() - dz_prof_start_ns);
    for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
        out[1] += (int64_t)atomic_load_explicit(&t->all.heap_count, memory_order_relaxed);
        out[2] += (int64_t)atomic_load_explicit(&t->all.heap_bytes, memory_order_relaxed);
        out[3] += (int64_t)atomic_load_explicit(&t->all.region_count, memory_order_relaxed);
        out[4] += (int64_t)atomic_load_explicit(&t->all.region_bytes, memory_order_relaxed);
    }
    dz_prof_unlock();
    out[5] = atomic_load(&dz_prof_held);
    out[6] = atomic_load(&dz_prof_most_held);
}

size_t dz_native_profile_rows(uint32_t table) {
    if ((table == DZ_PROF_FUNCTIONS || table == DZ_PROF_DROPS) && dz_prof_cost == 0) {
        /* The first time a running program asks; the report measures it again. */
        dz_prof_calibrate(dz_prof_me != NULL ? dz_prof_me : dz_prof_thread_start());
    }
    dz_prof_lock();
    uint32_t n = dz_prof_row_count(table);
    dz_prof_unlock();
    return n;
}

void dz_native_profile_row(uint32_t table, size_t id, int64_t* out) {
    memset(out, 0, 6 * sizeof *out);
    double ns = dz_prof_ns_per_tick();
    dz_prof_lock();
    if (id <= dz_prof_row_count(table)) {
        dz_prof_sum s = dz_prof_row_sum(table, (uint32_t)id);
        out[0] = (int64_t)s.at.line;
        switch (table) {
        case DZ_PROF_FUNCTIONS:
        case DZ_PROF_DROPS:
            out[1] = (int64_t)s.calls;
            out[2] = (int64_t)((double)s.own * ns);
            out[3] = (int64_t)((double)s.total * ns);
            break;
        case DZ_PROF_LINES:
            out[1] = (int64_t)s.heap_count;
            out[2] = (int64_t)s.heap_bytes;
            out[3] = (int64_t)s.region_count;
            out[4] = (int64_t)s.region_bytes;
            out[5] = s.held;
            break;
        case DZ_PROF_REGIONS:
            out[1] = (int64_t)s.calls;
            out[2] = (int64_t)s.most;
            break;
        default:
            out[1] = (int64_t)s.calls;
            out[2] = (int64_t)((double)s.total * ns);
            out[3] = (int64_t)((double)s.most * ns);
            break;
        }
    }
    dz_prof_unlock();
}

dz_str dz_native_profile_row_name(uint32_t table, size_t id) {
    dz_prof_lock();
    const char* name = id <= dz_prof_row_count(table) ? dz_prof_row_sum(table, (uint32_t)id).at.name : "";
    dz_prof_unlock();
    return dz_str_of(name, strlen(name));
}

dz_str dz_native_profile_row_file(uint32_t table, size_t id) {
    dz_prof_lock();
    const char* file = id <= dz_prof_row_count(table) ? dz_prof_row_sum(table, (uint32_t)id).at.file : "";
    dz_prof_unlock();
    return dz_str_of(file, strlen(file));
}

/* A zone's start, never 0, which is a zone that has been moved from; and the timed calls made
   by then, whose cost its time leaves out. */
uint64_t dz_native_profile_zone_start(void) {
    uint64_t now = dz_prof_ticks();
    return now != 0 ? now : 1;
}

uint64_t dz_native_profile_zone_calls(void) {
    return dz_prof_me != NULL ? dz_prof_me->timed : 0;
}

/* The number of the zones of a name, new or not. */
static uint32_t dz_prof_zone_id(dz_str name) {
    char* text = (char*)malloc(name.len + 1);
    if (text == NULL) { abort(); }
    memcpy(text, name.ptr, name.len);
    text[name.len] = 0;
    dz_prof_site site = {text, "", 0, 0};
    dz_prof_lock();
    uint32_t id = dz_prof_list_find(&dz_prof_zone_names, &site);
    if (id == 0) {
        dz_prof_site* kept = (dz_prof_site*)malloc(sizeof *kept);
        if (kept == NULL) { abort(); }
        *kept = site;
        id = dz_prof_list_put(&dz_prof_zone_names, kept);
        text = NULL;
    }
    dz_prof_unlock();
    free(text);
    return id;
}

/* The trace (T-0514): the zones and the slow calls, each on its thread's track, the latest of
   them, since a program may run for hours: `DZ_PROF_TRACED` of each, 4 MiB. A thread takes the
   next place with one atomic addition and no lock. `turn` is that place's number once it is
   written, so one being written as the trace is, is left out. */
enum { DZ_PROF_TRACED = 1 << 17, DZ_PROF_SLOW_NS = 100000, DZ_PROF_FOREIGN = 1 << 30 };
typedef struct dz_prof_event {
    _Atomic uint64_t turn; _Atomic uint64_t start; _Atomic uint64_t end; _Atomic uint64_t what;
} dz_prof_event;
typedef struct dz_prof_ring { _Atomic uint64_t next; dz_prof_event events[DZ_PROF_TRACED]; } dz_prof_ring;
static dz_prof_ring dz_prof_slow_calls;
static dz_prof_ring dz_prof_zones_done;

/* This thread's track: its number, or for one a C library started, one of its own. */
static uint32_t dz_prof_track(void) {
    static _Atomic uint32_t foreign;
    static _Thread_local uint32_t mine;
    if (dz_prof_number != 0) { return dz_prof_number; }
    if (mine == 0) { mine = (uint32_t)DZ_PROF_FOREIGN + atomic_fetch_add(&foreign, 1) + 1; }
    return mine;
}

static void dz_prof_traced(dz_prof_ring* ring, uint32_t id, uint64_t start, uint64_t end) {
    const uint64_t n = atomic_fetch_add_explicit(&ring->next, 1, memory_order_relaxed);
    dz_prof_event* e = &ring->events[n % DZ_PROF_TRACED];
    atomic_store(&e->turn, 0);
    atomic_store_explicit(&e->start, start, memory_order_relaxed);
    atomic_store_explicit(&e->end, end, memory_order_relaxed);
    atomic_store_explicit(&e->what, (uint64_t)dz_prof_track() << 32 | id, memory_order_relaxed);
    atomic_store(&e->turn, n + 1);
}

/* How long a tick is takes a while to know, so until then this is less than 100 microseconds
   of any clock, and `dz_prof_slow_call` says which calls took that long. */
uint64_t dz_prof_slow = 2000;

void dz_prof_slow_call(uint32_t id, uint64_t start, uint64_t end) {
    const uint64_t wall = dz_native_monotonic_nanos() - dz_prof_start_ns;
    const double ns = dz_prof_ns_per_tick();
    if (wall > 10000000 && *(volatile uint64_t*)&dz_prof_slow == 2000) {
        const uint64_t slow = (uint64_t)((double)DZ_PROF_SLOW_NS / ns);
        *(volatile uint64_t*)&dz_prof_slow = slow != 2000 ? slow : 2001;
    }
    if ((double)(end - start) * ns >= (double)DZ_PROF_SLOW_NS) {
        dz_prof_traced(&dz_prof_slow_calls, id, start, end);
    }
}

void dz_native_profile_zone_end(dz_str name, uint64_t start, uint64_t calls) {
    const uint64_t end = dz_prof_ticks();
    uint64_t spent = end - start;
    dz_prof_table* t = dz_prof_my_table != NULL ? dz_prof_my_table : dz_prof_table_start();
    dz_prof_zone* z = atomic_load_explicit(&t->zones, memory_order_relaxed);
    while (z != NULL && !(z->key == (const char*)name.ptr && z->len == name.len)) {
        z = z->next;
    }
    if (z == NULL) {
        z = (dz_prof_zone*)calloc(1, sizeof *z);
        if (z == NULL) { abort(); }
        z->key = (const char*)name.ptr;
        z->len = name.len;
        z->id = dz_prof_zone_id(name);
        z->next = atomic_load_explicit(&t->zones, memory_order_relaxed);
        atomic_store(&t->zones, z);
    }
    dz_prof_traced(&dz_prof_zones_done, z->id, start, end);
    calls = dz_native_profile_zone_calls() - calls;
    dz_prof_add(&z->count, 1);
    dz_prof_add(&z->total, spent);
    dz_prof_add(&z->calls, calls);
    if (spent > atomic_load_explicit(&z->most, memory_order_relaxed)) {
        atomic_store_explicit(&z->most, spent, memory_order_relaxed);
        atomic_store_explicit(&z->most_calls, calls, memory_order_relaxed);
    }
}

/* The log's latest lines (T-0513), as many as fit in the numbers below: a program may log for
   hours. Each has its time, thread, level, text and place. The time is both clocks': ticks, for
   the trace, and nanoseconds, since how long a tick is comes out a little different each time it
   is worked out, and a line would seem to be before the one above it. */
enum { DZ_PROF_LOGGED = 8192, DZ_PROF_LOGGED_BYTES = 4 << 20, DZ_PROF_LOGGED_TEXT = 4096 };
typedef struct dz_prof_logged {
    uint64_t at; uint64_t ns; dz_loc where; char* text; uint32_t len; uint32_t thread; uint32_t track; uint32_t level;
} dz_prof_logged;
static dz_prof_logged dz_prof_log_lines[DZ_PROF_LOGGED];
/* The number of the first still kept, and of the next. */
static uint64_t dz_prof_log_first;
static uint64_t dz_prof_log_next;
static size_t dz_prof_log_bytes;

static void dz_prof_log(uint32_t level, dz_str text, dz_loc where) {
    dz_prof_logged line;
    size_t len = text.len;
    if (len > DZ_PROF_LOGGED_TEXT) {
        len = DZ_PROF_LOGGED_TEXT;
        while (len > 0 && (((const uint8_t*)text.ptr)[len] & 0xC0) == 0x80) { len--; }
    }
    line.text = (char*)malloc(len + 1);
    if (line.text == NULL) { return; }
    if (len != 0) { memcpy(line.text, text.ptr, len); }
    line.text[len] = 0;
    line.where = where;
    line.len = (uint32_t)len;
    line.thread = dz_prof_number;
    line.track = dz_prof_track();
    line.level = level;
    dz_prof_lock();
    /* Under the lock, so the lines are in the order of their times. */
    line.at = dz_prof_ticks();
    line.ns = dz_native_monotonic_nanos() - dz_prof_start_ns;
    dz_prof_log_bytes += len;
    while (dz_prof_log_next != dz_prof_log_first
           && (dz_prof_log_next - dz_prof_log_first == DZ_PROF_LOGGED || dz_prof_log_bytes > DZ_PROF_LOGGED_BYTES)) {
        dz_prof_logged* old = &dz_prof_log_lines[dz_prof_log_first % DZ_PROF_LOGGED];
        dz_prof_log_bytes -= old->len;
        free(old->text);
        dz_prof_log_first++;
    }
    dz_prof_log_lines[dz_prof_log_next % DZ_PROF_LOGGED] = line;
    dz_prof_log_next++;
    dz_prof_unlock();
}

/* How many lines have been logged since the program started: they are numbered from 0. */
uint64_t dz_native_profile_log_lines(void) {
    dz_prof_lock();
    const uint64_t n = dz_prof_log_next;
    dz_prof_unlock();
    return n;
}

/* Line `number` if it is still kept: its time, thread, level, line in its file and length, and
   its text, which is at most `DZ_PROF_LOGGED_TEXT` bytes. */
bool dz_native_profile_log_line(uint64_t number, int64_t* out, uint8_t* text) {
    dz_prof_lock();
    const bool kept = number >= dz_prof_log_first && number < dz_prof_log_next;
    if (kept) {
        const dz_prof_logged* l = &dz_prof_log_lines[number % DZ_PROF_LOGGED];
        out[0] = (int64_t)l->ns;
        out[1] = (int64_t)l->thread;
        out[2] = (int64_t)l->level;
        out[3] = (int64_t)l->where->line;
        out[4] = (int64_t)l->len;
        memcpy(text, l->text, l->len);
    }
    dz_prof_unlock();
    return kept;
}

dz_str dz_native_profile_log_file(uint64_t number) {
    dz_prof_lock();
    const bool kept = number >= dz_prof_log_first && number < dz_prof_log_next;
    const char* file = kept ? dz_prof_log_lines[number % DZ_PROF_LOGGED].where->file : NULL;
    dz_prof_unlock();
    file = file != NULL ? file : "";
    return dz_str_of(file, strlen(file));
}

/* The report's memory: what was allocated and held by line, and what the regions held. `early`
   is a run that did not come to its end, whose lines at the end say what it was using. */
static void dz_prof_write_memory(FILE* f, bool early) {
    uint32_t lines = dz_prof_lines.count < DZ_PROF_PAGE * DZ_PROF_PAGES ? dz_prof_lines.count : DZ_PROF_PAGE * DZ_PROF_PAGES - 1;
    dz_prof_line all = {0};
    for (int pass = 0; pass < 2; pass++) {
        const char* comma = "";
        for (uint32_t id = 0; id <= lines; id++) {
            dz_prof_line sum = {0};
            int64_t held = 0;
            for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
                dz_prof_line* page = atomic_load(&t->pages[id / DZ_PROF_PAGE]);
                if (page != NULL) {
                    dz_prof_line* l = &page[id % DZ_PROF_PAGE];
                    sum.heap_count += l->heap_count;
                    sum.heap_bytes += l->heap_bytes;
                    sum.region_count += l->region_count;
                    sum.region_bytes += l->region_bytes;
                    held += atomic_load(&l->held);
                }
            }
            if (pass == 0) {
                all.heap_count += sum.heap_count;
                all.heap_bytes += sum.heap_bytes;
                all.region_count += sum.region_count;
                all.region_bytes += sum.region_bytes;
                continue;
            }
            int64_t peak = id < dz_prof_peak_cap ? dz_prof_peak_lines[id] : 0;
            if (sum.heap_count == 0 && sum.region_count == 0 && peak <= 0 && held <= 0) {
                continue;
            }
            static const dz_prof_site none = {"", "", 0, 0};
            const dz_prof_site* site = id == 0 ? &none : dz_prof_lines.sites[id];
            fprintf(f, "%s\n      {\"function\": ", comma);
            dz_prof_json_string(f, site->name);
            fprintf(f, ", \"file\": ");
            dz_prof_json_string(f, site->file);
            fprintf(f, ", \"line\": %u, \"heap_allocations\": %llu, \"heap_bytes\": %llu, \"region_allocations\": %llu, \"region_bytes\": %llu, \"held_at_peak\": %llu, \"held_at_end\": %llu}",
                    (unsigned)site->line, (unsigned long long)sum.heap_count, (unsigned long long)sum.heap_bytes,
                    (unsigned long long)sum.region_count, (unsigned long long)sum.region_bytes,
                    (unsigned long long)(peak > 0 ? peak : 0), (unsigned long long)(held > 0 ? held : 0));
            comma = ",";
        }
        if (pass == 0) {
            fprintf(f, ",\n  \"memory\": {\n    \"ended_early\": %s,\n    \"heap_allocations\": %llu,\n    \"heap_bytes\": %llu,\n    \"region_allocations\": %llu,\n    \"region_bytes\": %llu,\n    \"most_held\": %llu,\n    \"lines\": [",
                    early ? "true" : "false", (unsigned long long)all.heap_count, (unsigned long long)all.heap_bytes,
                    (unsigned long long)all.region_count, (unsigned long long)all.region_bytes,
                    (unsigned long long)atomic_load(&dz_prof_most_held));
        }
    }
    fprintf(f, "\n    ],\n    \"regions\": [");
    const char* comma = "";
    for (dz_prof_region* known = dz_prof_known_regions; known != NULL; known = known->next) {
        uint64_t opened = 0;
        uint64_t most = 0;
        int64_t peak = 0;
        for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
            for (dz_prof_regions* r = atomic_load(&t->regions); r != NULL; r = r->next) {
                if (r->site == known->site) {
                    opened += r->opened;
                    most = r->most > most ? r->most : most;
                }
            }
        }
        for (size_t i = 0; i < dz_prof_peak_region_count; i++) {
            if (dz_prof_peak_regions[i].site == known->site) {
                peak += dz_prof_peak_regions[i].held;
            }
        }
        if (opened == 0) {
            continue;
        }
        fprintf(f, "%s\n      {\"function\": ", comma);
        dz_prof_json_string(f, known->at.name);
        fprintf(f, ", \"file\": ");
        dz_prof_json_string(f, known->at.file);
        fprintf(f, ", \"line\": %u, \"opened\": %llu, \"most_held\": %llu, \"held_at_peak\": %llu}",
                (unsigned)known->at.line, (unsigned long long)opened, (unsigned long long)most,
                (unsigned long long)(peak > 0 ? peak : 0));
        comma = ",";
    }
    fprintf(f, "\n    ]\n  }");
}

/* `ticks` in nanoseconds, less than none being none. */
static unsigned long long dz_prof_ns(double ticks, double ns_per_tick) {
    return (unsigned long long)(ticks > 0 ? ticks * ns_per_tick : 0.0);
}

static uint64_t dz_prof_between(uint64_t from, uint64_t to) { return to > from ? to - from : 0; }

/* A row's place: its function or type, file and line. */
static void dz_prof_write_place(FILE* f, const char* key, const dz_prof_site* site) {
    static const dz_prof_site none = {"", "", 0, 0};
    site = site == NULL ? &none : site;
    fprintf(f, "\"%s\": ", key);
    dz_prof_json_string(f, site->name);
    fprintf(f, ", \"file\": ");
    dz_prof_json_string(f, site->file);
    fprintf(f, ", \"line\": %u", (unsigned)site->line);
}

/* How many threads are listed one by one in a row, whose sums are of all of them: a program
   that starts one for each small job has tens of thousands. */
enum { DZ_PROF_LISTED = 256 };

static void dz_prof_write_drops(FILE* f, double ns_per_tick) {
    const char* comma = "";
    fprintf(f, ",\n  \"drops\": [");
    for (uint32_t id = 1; id <= dz_prof_types.count; id++) {
        uint64_t drops = 0;
        double self = 0.0;
        double total = 0.0;
        for (dz_prof_thread* t = dz_prof_threads; t != NULL; t = t->next) {
            if (id < t->drop_cap) {
                const dz_prof_slot* d = &t->drop_slots[id];
                drops += d->calls;
                self += (double)d->self - (double)d->child_calls * (double)dz_prof_cost;
                total += (double)d->total - (double)d->below_calls * (double)dz_prof_cost;
            }
        }
        if (drops == 0) {
            continue;
        }
        fprintf(f, "%s\n    {", comma);
        dz_prof_write_place(f, "type", dz_prof_types.sites[id]);
        fprintf(f, ", \"drops\": %llu, \"self_ns\": %llu, \"total_ns\": %llu}", (unsigned long long)drops,
                dz_prof_ns(self, ns_per_tick), dz_prof_ns(total, ns_per_tick));
        comma = ",";
    }
    fprintf(f, "\n  ]");
}

static void dz_prof_write_waits(FILE* f, double ns_per_tick) {
    static const char* const kinds[DZ_PROF_WAITS] = {"mutex", "once", "channel", "region", "receive", "parallel"};
    const char* comma = "";
    fprintf(f, ",\n  \"waits\": [");
    for (uint32_t id = 0; id <= dz_prof_lines.count && id < DZ_PROF_PAGE * DZ_PROF_PAGES; id++) {
        for (uint32_t kind = 0; kind < DZ_PROF_WAITS; kind++) {
            dz_prof_wait all = {0};
            uint32_t listed = 0;
            for (int pass = 0; pass < 2; pass++) {
                for (dz_prof_table* t = atomic_load(&dz_prof_tables); t != NULL; t = t->next) {
                    const dz_prof_wait* page = atomic_load_explicit(&t->waits[id / DZ_PROF_PAGE], memory_order_acquire);
                    if (page == NULL) {
                        continue;
                    }
                    const dz_prof_wait w = page[id % DZ_PROF_PAGE * DZ_PROF_WAITS + kind];
                    if (pass == 0) {
                        all.times += w.times;
                        all.waited += w.waited;
                        all.ticks += w.ticks;
                        all.longest = w.longest > all.longest ? w.longest : all.longest;
                    } else if (w.times != 0 && listed < DZ_PROF_LISTED) {
                        fprintf(f, "%s{\"thread\": %u, \"times\": %llu, \"waited\": %llu, \"wait_ns\": %llu}",
                                listed == 0 ? "" : ", ", (unsigned)t->number, (unsigned long long)w.times,
                                (unsigned long long)w.waited, dz_prof_ns((double)w.ticks, ns_per_tick));
                        listed++;
                    }
                }
                if (all.times == 0) {
                    break;
                }
                if (pass == 0) {
                    fprintf(f, "%s\n    {\"for\": \"%s\", ", comma, kinds[kind]);
                    dz_prof_write_place(f, "function", id == 0 ? NULL : dz_prof_lines.sites[id]);
                    fprintf(f, ", \"times\": %llu, \"waited\": %llu, \"wait_ns\": %llu, \"longest_ns\": %llu, \"by_thread\": [",
                            (unsigned long long)all.times, (unsigned long long)all.waited,
                            dz_prof_ns((double)all.ticks, ns_per_tick), dz_prof_ns((double)all.longest, ns_per_tick));
                    comma = ",";
                } else {
                    fprintf(f, "]}");
                }
            }
        }
    }
    fprintf(f, "\n  ]");
}

/* What each thread took, as `thread_starts`' rows and the threads in them say it. A join's
   `end` is the part of it after the thread had done its work. `now` stands for the end of
   what is still running. */
typedef struct dz_prof_took { uint64_t made; uint64_t start; uint64_t run; uint64_t join; uint64_t end; } dz_prof_took;
static dz_prof_took dz_prof_took_of(dz_prof_started* s, uint64_t now) {
    const uint64_t began = atomic_load(&s->began);
    const uint64_t ended = atomic_load(&s->ended);
    dz_prof_took t = {0};
    t.made = dz_prof_between(s->asked, s->made);
    t.start = dz_prof_between(s->asked, began != 0 ? began : now);
    t.run = began != 0 ? dz_prof_between(began, ended != 0 ? ended : now) : 0;
    if (s->joined != 0) {
        t.join = dz_prof_between(s->join, s->joined);
        t.end = dz_prof_between(ended > s->join ? ended : s->join, s->joined);
    }
    return t;
}

static void dz_prof_write_starts(FILE* f, uint64_t now, double ns_per_tick) {
    const char* comma = "";
    fprintf(f, ",\n  \"thread_starts\": [");
    for (dz_prof_started* first = dz_prof_first_started; first != NULL; first = first->next) {
        if (first->told) {
            continue;
        }
        uint64_t threads = 0;
        uint64_t joined = 0;
        dz_prof_took all = {0};
        dz_prof_took most = {0};
        for (dz_prof_started* s = first; s != NULL; s = s->next) {
            if (s->at != first->at || s->worker != first->worker) {
                continue;
            }
            const dz_prof_took t = dz_prof_took_of(s, now);
            threads++;
            joined += s->joined != 0;
            all.made += t.made;
            all.start += t.start;
            all.run += t.run;
            all.join += t.join;
            all.end += t.end;
            most.start = t.start > most.start ? t.start : most.start;
            most.end = t.end > most.end ? t.end : most.end;
        }
        fprintf(f, "%s\n    {\"by\": \"%s\", ", comma, first->worker ? "parallel" : "spawn");
        dz_prof_write_place(f, "function", first->at);
        fprintf(f, ", \"threads\": %llu, \"spawn_ns\": %llu, \"start_ns\": %llu, \"longest_start_ns\": %llu, \"run_ns\": %llu, \"joined\": %llu, \"join_ns\": %llu, \"join_end_ns\": %llu, \"longest_join_end_ns\": %llu, \"each\": [",
                (unsigned long long)threads, dz_prof_ns((double)all.made, ns_per_tick),
                dz_prof_ns((double)all.start, ns_per_tick), dz_prof_ns((double)most.start, ns_per_tick),
                dz_prof_ns((double)all.run, ns_per_tick), (unsigned long long)joined,
                dz_prof_ns((double)all.join, ns_per_tick), dz_prof_ns((double)all.end, ns_per_tick),
                dz_prof_ns((double)most.end, ns_per_tick));
        comma = ",";
        uint32_t listed = 0;
        for (dz_prof_started* s = first; s != NULL; s = s->next) {
            if (s->at != first->at || s->worker != first->worker) {
                continue;
            }
            s->told = true;
            if (listed == DZ_PROF_LISTED) {
                continue;
            }
            const dz_prof_took t = dz_prof_took_of(s, now);
            fprintf(f, "%s\n      {\"thread\": %u, \"spawn_ns\": %llu, \"start_ns\": %llu, \"run_ns\": %llu, \"joined\": %s, \"join_ns\": %llu, \"join_end_ns\": %llu}",
                    listed == 0 ? "" : ",", (unsigned)s->number, dz_prof_ns((double)t.made, ns_per_tick),
                    dz_prof_ns((double)t.start, ns_per_tick), dz_prof_ns((double)t.run, ns_per_tick),
                    s->joined != 0 ? "true" : "false", dz_prof_ns((double)t.join, ns_per_tick),
                    dz_prof_ns((double)t.end, ns_per_tick));
            listed++;
        }
        fprintf(f, "\n    ]}");
    }
    fprintf(f, "\n  ]");
}

/* What goes on the trace: a call, a zone or a line of the log. */
enum { DZ_PROF_ON_CALL, DZ_PROF_ON_ZONE, DZ_PROF_ON_LINE };
typedef struct dz_prof_mark { uint64_t start; uint64_t end; uint32_t track; uint32_t kind; uint64_t id; } dz_prof_mark;

/* By thread, then by start, what holds another before it. */
static int dz_prof_mark_order(const void* a, const void* b) {
    const dz_prof_mark* x = (const dz_prof_mark*)a;
    const dz_prof_mark* y = (const dz_prof_mark*)b;
    if (x->track != y->track) { return x->track < y->track ? -1 : 1; }
    if (x->start != y->start) { return x->start < y->start ? -1 : 1; }
    if (x->end != y->end) { return x->end > y->end ? -1 : 1; }
    return (x->kind > y->kind) - (x->kind < y->kind);
}

static size_t dz_prof_marks_of(dz_prof_mark* out, dz_prof_ring* ring, uint32_t kind) {
    const uint64_t next = atomic_load(&ring->next);
    size_t n = 0;
    for (uint64_t i = next > DZ_PROF_TRACED ? next - DZ_PROF_TRACED : 0; i < next; i++) {
        dz_prof_event* e = &ring->events[i % DZ_PROF_TRACED];
        if (atomic_load(&e->turn) != i + 1) { continue; }
        const uint64_t what = atomic_load_explicit(&e->what, memory_order_relaxed);
        const uint32_t id = (uint32_t)what;
        dz_prof_mark m = {
            atomic_load_explicit(&e->start, memory_order_relaxed), atomic_load_explicit(&e->end, memory_order_relaxed),
            (uint32_t)(what >> 32), kind, id,
        };
        if (atomic_load(&e->turn) != i + 1) { continue; }
        if (kind == DZ_PROF_ON_CALL && (dz_prof_functions.sites[id] == &dz_prof_cal_outer || dz_prof_functions.sites[id] == &dz_prof_cal_inner)) {
            continue;
        }
        out[n++] = m;
    }
    return n;
}

/* How many of the trace's events were let go to keep it in bounds: the earliest. */
static uint64_t dz_prof_left_out(void) {
    const uint64_t calls = atomic_load(&dz_prof_slow_calls.next);
    const uint64_t zones = atomic_load(&dz_prof_zones_done.next);
    return (calls > DZ_PROF_TRACED ? calls - DZ_PROF_TRACED : 0) + (zones > DZ_PROF_TRACED ? zones - DZ_PROF_TRACED : 0)
        + dz_prof_log_first;
}

/* `"ts": 12.345`: microseconds since the start, whose point no locale changes. */
static void dz_prof_trace_time(FILE* f, const char* key, double ns) {
    const unsigned long long n = ns > 0.0 ? (unsigned long long)ns : 0;
    fprintf(f, ", \"%s\": %llu.%03u", key, n / 1000, (unsigned)(n % 1000));
}

static void dz_prof_trace_place(FILE* f, const char* file, uint32_t line) {
    char at[1024];
    snprintf(at, sizeof at, "%s:%u", file, (unsigned)line);
    dz_prof_json_string(f, at);
}

/* A thread's name on the trace, and its place among the others. */
static void dz_prof_trace_thread(FILE* f, uint32_t track, const char* name) {
    fprintf(f, ",\n{\"ph\": \"M\", \"pid\": 1, \"tid\": %u, \"name\": \"thread_name\", \"args\": {\"name\": ", (unsigned)track);
    dz_prof_json_string(f, name);
    fprintf(f, "}},\n{\"ph\": \"M\", \"pid\": 1, \"tid\": %u, \"name\": \"thread_sort_index\", \"args\": {\"sort_index\": %u}}",
            (unsigned)track, (unsigned)track);
}

/* Whether anything is on `track`: the marks are sorted by it. */
static bool dz_prof_track_used(const dz_prof_mark* marks, size_t n, uint32_t track) {
    size_t from = 0;
    size_t to = n;
    while (from < to) {
        const size_t mid = from + (to - from) / 2;
        if (marks[mid].track < track) { from = mid + 1; } else { to = mid; }
    }
    return from < n && marks[from].track == track;
}

static void dz_prof_trace_line(FILE* f, const dz_prof_logged* l) {
    static const char* const levels[] = {"debug", "info", "warn", "error", "panic"};
    const char* level = levels[l->level < 5 ? l->level : 4];
    /* Its first line is what the timeline shows; the whole of it is with it. */
    char* end = strchr(l->text, '\n');
    if (end != NULL) { *end = 0; }
    const size_t len = strlen(l->text) + 16;
    char* name = (char*)malloc(len);
    if (name != NULL) { snprintf(name, len, "%s: %s", level, l->text); }
    if (end != NULL) { *end = '\n'; }
    fprintf(f, "\"i\", \"s\": \"t\", \"cat\": \"log\", \"name\": ");
    dz_prof_json_string(f, name != NULL ? name : level);
    free(name);
    fprintf(f, ", \"args\": {\"level\": \"%s\", \"text\": ", level);
    dz_prof_json_string(f, l->text);
    fprintf(f, ", \"at\": ");
    dz_prof_trace_place(f, l->where->file, l->where->line);
    fputc('}', f);
}

/* The trace, beside the report: `game.trace.json`, in the form Chrome's trace viewer and
   Perfetto read. Times are as they were, with the timing of what was called in them. */
static void dz_prof_write_trace(const char* report, double ns_per_tick) {
    const size_t len = strlen(report);
    const size_t stem = len > 5 && strcmp(report + len - 5, ".json") == 0 ? len - 5 : len;
    char* path = (char*)malloc(stem + 12);
    const uint64_t lines = dz_prof_log_next - dz_prof_log_first;
    dz_prof_mark* marks = (dz_prof_mark*)malloc(((size_t)DZ_PROF_TRACED * 2 + (size_t)lines + 1) * sizeof *marks);
    if (path == NULL || marks == NULL) {
        free(path);
        free(marks);
        fprintf(stderr, "profile: no memory to write the trace\n");
        return;
    }
    memcpy(path, report, stem);
    memcpy(path + stem, ".trace.json", 12);
    FILE* f = dz_prof_open(path);
    if (f == NULL) {
        fprintf(stderr, "profile: could not write %s\n", path);
        free(path);
        free(marks);
        return;
    }
    size_t n = dz_prof_marks_of(marks, &dz_prof_slow_calls, DZ_PROF_ON_CALL);
    n += dz_prof_marks_of(marks + n, &dz_prof_zones_done, DZ_PROF_ON_ZONE);
    for (uint64_t i = dz_prof_log_first; i < dz_prof_log_next; i++) {
        const dz_prof_logged* l = &dz_prof_log_lines[i % DZ_PROF_LOGGED];
        dz_prof_mark m = {l->at, l->at, l->track, DZ_PROF_ON_LINE, i};
        marks[n++] = m;
    }
    qsort(marks, n, sizeof *marks, &dz_prof_mark_order);
    const char* name = path + stem;
    while (name > path && name[-1] != '/' && name[-1] != '\\') { name--; }
    fprintf(f, "{\"displayTimeUnit\": \"ms\", \"otherData\": {\"calls_from_us\": %d, \"earlier_events_left_out\": %llu},\n\"traceEvents\": [\n"
            "{\"ph\": \"M\", \"pid\": 1, \"tid\": 1, \"name\": \"process_name\", \"args\": {\"name\": ",
            DZ_PROF_SLOW_NS / 1000, (unsigned long long)dz_prof_left_out());
    path[stem] = 0;
    dz_prof_json_string(f, name);
    fprintf(f, "}}");
    if (dz_prof_track_used(marks, n, 1)) { dz_prof_trace_thread(f, 1, "main"); }
    for (dz_prof_started* s = dz_prof_first_started; s != NULL; s = s->next) {
        if (!dz_prof_track_used(marks, n, s->number)) { continue; }
        char who[1024];
        if (s->worker) {
            snprintf(who, sizeof who, "parallel worker %u", (unsigned)s->number);
        } else if (s->at != NULL) {
            snprintf(who, sizeof who, "thread %u, from %s:%u", (unsigned)s->number, s->at->file, (unsigned)s->at->line);
        } else {
            snprintf(who, sizeof who, "thread %u", (unsigned)s->number);
        }
        dz_prof_trace_thread(f, s->number, who);
    }
    for (size_t i = 0; i < n; i++) {
        const dz_prof_mark* m = &marks[i];
        if (i == 0 || m->track != marks[i - 1].track) {
            if (m->track > DZ_PROF_FOREIGN) { dz_prof_trace_thread(f, m->track, "a thread not Dazzle's"); }
        }
        const double at = m->start > dz_prof_start_ticks ? (double)(m->start - dz_prof_start_ticks) * ns_per_tick : 0.0;
        fprintf(f, ",\n{\"pid\": 1, \"tid\": %u", (unsigned)m->track);
        dz_prof_trace_time(f, "ts", at);
        fprintf(f, ", \"ph\": ");
        if (m->kind == DZ_PROF_ON_LINE) {
            dz_prof_trace_line(f, &dz_prof_log_lines[m->id % DZ_PROF_LOGGED]);
            fputc('}', f);
            continue;
        }
        const double spent = (double)(m->end - m->start) * ns_per_tick;
        const bool zone = m->kind == DZ_PROF_ON_ZONE;
        const dz_prof_site* site = (zone ? &dz_prof_zone_names : &dz_prof_functions)->sites[m->id];
        /* On a thread's track one thing is inside another or beside it, a zone being a block. */
        fprintf(f, "\"X\"");
        dz_prof_trace_time(f, "dur", spent);
        fprintf(f, ", \"cat\": \"%s\", \"name\": ", zone ? "zone" : "call");
        dz_prof_json_string(f, site->name);
        if (!zone) {
            fprintf(f, ", \"args\": {\"at\": ");
            dz_prof_trace_place(f, site->file, site->line);
            fputc('}', f);
        }
        fputc('}', f);
    }
    fprintf(f, "\n]}\n");
    fclose(f);
    free(marks);
    free(path);
}

/* Adds every thread's table up and writes the report, once: at exit, or at a panic, so the
   run that crashed is the one reported. A call still on this thread's stack is ended now, so
   `main`'s time is counted when the program exits from below it. Another thread's table is
   read as it stands. */
void dz_prof_finish(void) {
    /* Early is while any thread is still in a function, a panic or an `exit` from anywhere, or
       still runs, and then the statics it may be using are not dropped (§7.7). */
    bool early = atomic_load(&dz_threads_running) != 0;
    dz_prof_lock();
    for (dz_prof_thread* t = dz_prof_threads; t != NULL; t = t->next) {
        early = early || *(volatile uint32_t*)&t->depth != 0;
    }
    dz_prof_unlock();
    dz_prof_before_less();
    if (dz_prof_me != NULL) {
        while (dz_prof_me->drop_depth != 0) {
            dz_prof_drop_exit();
        }
        while (dz_prof_me->depth != 0) {
            dz_prof_exit();
        }
    }
    dz_prof_lock();
    bool started = !dz_prof_finished && dz_prof_threads != NULL;
    dz_prof_unlock();
    if (!started) {
        return;
    }
    dz_prof_calibrate(dz_prof_me != NULL ? dz_prof_me : dz_prof_thread_start());
    dz_prof_lock();
    if (dz_prof_finished) {
        dz_prof_unlock();
        return;
    }
    dz_prof_finished = 1;
    const uint64_t now = dz_prof_ticks();
    uint64_t ticks = now - dz_prof_start_ticks;
    uint64_t wall = dz_native_monotonic_nanos() - dz_prof_start_ns;
    double ns_per_tick = ticks != 0 ? (double)wall / (double)ticks : 1.0;
    /* In hundredths, since `%.2f` writes the point of whatever locale the program set. */
    const double cost = (double)dz_prof_cost * ns_per_tick * 100.0;
    const char* path = dz_prof_path();
    FILE* f = dz_prof_open(path);
    if (f == NULL) {
        fprintf(stderr, "profile: could not write %s\n", path);
        dz_prof_unlock();
        return;
    }
    uint32_t threads = 0;
    uint64_t timed = 0;
    uint64_t timed_drops = 0;
    for (dz_prof_thread* t = dz_prof_threads; t != NULL; t = t->next) {
        /* One that only dropped something ran no timed function. */
        threads += t->cap != 0;
        for (uint32_t id = 1; id < t->cap; id++) {
            timed += t->slots[id].calls;
        }
        for (uint32_t id = 1; id < t->drop_cap; id++) {
            timed_drops += t->drop_slots[id].calls;
        }
    }
    uint64_t peak_kib;
    uint64_t faults;
    dz_prof_memory(&peak_kib, &faults);
    fprintf(f, "{\n  \"dz_profile\": 1,\n  \"wall_ns\": %llu,\n  \"peak_memory_kib\": %llu,\n  \"page_faults\": %llu,\n  \"threads\": %u,\n  \"timed_calls\": %llu,\n  \"call_cost_ns\": %llu.%02u,\n  \"timed_drops\": %llu,\n  \"functions\": [",
            (unsigned long long)wall, (unsigned long long)peak_kib, (unsigned long long)faults, (unsigned)threads,
            (unsigned long long)timed, (unsigned long long)cost / 100, (unsigned)((unsigned long long)cost % 100),
            (unsigned long long)timed_drops);
    const char* comma = "";
    for (uint32_t id = 1; id <= dz_prof_functions.count; id++) {
        uint64_t calls = 0;
        double self = 0.0;
        double total = 0.0;
        for (dz_prof_thread* t = dz_prof_threads; t != NULL; t = t->next) {
            if (id < t->cap) {
                dz_prof_slot* slot = &t->slots[id];
                calls += slot->calls;
                self += (double)slot->self - (double)slot->child_calls * (double)dz_prof_cost;
                total += (double)slot->total - (double)slot->below_calls * (double)dz_prof_cost;
            }
        }
        if (calls == 0) {
            continue;
        }
        dz_prof_site* site = dz_prof_functions.sites[id];
        fprintf(f, "%s\n    {\"name\": ", comma);
        dz_prof_json_string(f, site->name);
        fprintf(f, ", \"file\": ");
        dz_prof_json_string(f, site->file);
        fprintf(f, ", \"line\": %u, \"calls\": %llu, \"self_ns\": %llu, \"total_ns\": %llu}",
                (unsigned)site->line, (unsigned long long)calls,
                (unsigned long long)(self > 0 ? self * ns_per_tick : 0.0),
                (unsigned long long)(total > 0 ? total * ns_per_tick : 0.0));
        comma = ",";
    }
    fprintf(f, "\n  ],\n  \"zones\": [");
    comma = "";
    for (uint32_t id = 1; id <= dz_prof_zone_names.count; id++) {
        dz_prof_sum z = dz_prof_row_sum(DZ_PROF_ZONES, id);
        fprintf(f, "%s\n    {\"name\": ", comma);
        dz_prof_json_string(f, z.at.name);
        fprintf(f, ", \"count\": %llu, \"total_ns\": %llu, \"most_ns\": %llu}", (unsigned long long)z.calls,
                (unsigned long long)((double)z.total * ns_per_tick), (unsigned long long)((double)z.most * ns_per_tick));
        comma = ",";
    }
    fprintf(f, "\n  ]");
    dz_prof_write_memory(f, early);
    dz_prof_write_drops(f, ns_per_tick);
    dz_prof_write_waits(f, ns_per_tick);
    dz_prof_write_starts(f, now, ns_per_tick);
    fprintf(f, ",\n  \"trace_left_out\": %llu\n}\n", (unsigned long long)dz_prof_left_out());
    fclose(f);
    dz_prof_write_trace(path, ns_per_tick);
    dz_prof_unlock();
}
#endif
