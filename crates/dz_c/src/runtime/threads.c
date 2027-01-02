// --- threads (spec §22.3) ------------------------------------------------------------

// The threads `spawn` started that have not ended, `#[thread_local]` drops included. A static
// may be dropped only when there is none (D-0186). A thread calling `exit` is one itself.
static _Atomic size_t dz_threads_running = 0;

static void dz_thread_statics_finish(void);

// What `dz_thread_room` gave this thread, last first.
typedef struct dz_thread_had { struct dz_thread_had* next; void** at; } dz_thread_had;
static _Thread_local dz_thread_had* dz_thread_rooms;

void dz_thread_room(void** at, size_t size) {
    dz_thread_had* room = (dz_thread_had*)malloc(sizeof *room);
    *at = calloc(1, size);
    if (room == NULL || *at == NULL) { dz_panic("no memory left for a thread's statics"); }
    room->next = dz_thread_rooms;
    room->at = at;
    dz_thread_rooms = room;
    dz_thread_statics_register();
}

static void dz_thread_rooms_free(void) {
    while (dz_thread_rooms != NULL) {
        dz_thread_had* room = dz_thread_rooms;
        dz_thread_rooms = room->next;
        free(*room->at);
        *room->at = NULL;
        free(room);
    }
}

static void dz_thread_counted(void) {
    atomic_fetch_add_explicit(&dz_threads_running, 1, memory_order_relaxed);
}
// The last a thread does with the program's statics: what it wrote in them is seen by the
// thread that then finds none running.
static void dz_thread_uncounted(void) {
    atomic_fetch_sub_explicit(&dz_threads_running, 1, memory_order_release);
}

// This thread's number, in the order threads first ask, for what is kept apart by thread.
size_t dz_native_thread_number(void) {
    static _Atomic size_t next = 0;
    static _Thread_local size_t mine = 0;
    if (mine == 0) { mine = atomic_fetch_add_explicit(&next, 1, memory_order_relaxed) + 1; }
    return mine - 1;
}

#if DZ_PROFILE
// What the profiler times of each thread (T-0515), with the rest of it below.
struct dz_prof_started;
static size_t dz_prof_thread_begin(void (*entry)(uint8_t*), uint8_t* context, bool spawned);
static struct dz_prof_started* dz_prof_let_go(size_t handle, bool joining);
static void dz_prof_joined(struct dz_prof_started* thread);
static void dz_prof_block_waited(dz_prof_site* at, bool waited, uint64_t ticks);
#endif

#if defined(_WIN32)
// `Mutex`'s lock: an SRW lock, which is one pointer-sized word that is zero when free, as a
// `Mutex`'s state is, so it needs no constructor and can start in a static; as the C++ shim's.
_Static_assert(sizeof(SRWLOCK) == sizeof(size_t), "a Mutex's state must hold an SRWLOCK");

void dz_native_mutex_lock(size_t* state) {
    if (dz_panic_may_hold()) {
        const uint64_t since = dz_native_monotonic_nanos();
        while (!TryAcquireSRWLockExclusive((PSRWLOCK)(void*)state)) { dz_panic_try_again(since); }
        return;
    }
    AcquireSRWLockExclusive((PSRWLOCK)(void*)state);
}
void dz_native_mutex_unlock(size_t* state) { ReleaseSRWLockExclusive((PSRWLOCK)(void*)state); }
bool dz_native_mutex_lock_waited(size_t* state) {
    if (TryAcquireSRWLockExclusive((PSRWLOCK)(void*)state)) { return false; }
    dz_native_mutex_lock(state);
    return true;
}

// A channel's signal, which its receiver waits on: a condition variable, one word that is
// zero when no one waits, beside the SRW lock that guards the queue.
_Static_assert(sizeof(CONDITION_VARIABLE) == sizeof(size_t), "a signal must hold a CONDITION_VARIABLE");

void dz_native_signal_wait(size_t* signal, size_t* lock) {
    SleepConditionVariableSRW((PCONDITION_VARIABLE)(void*)signal, (PSRWLOCK)(void*)lock, INFINITE, 0);
}
void dz_native_signal_notify(size_t* signal) { WakeAllConditionVariable((PCONDITION_VARIABLE)(void*)signal); }

// `spawn`'s thread: `entry(context)` on a new thread; 0 when none could start. The handle is
// the thread's own, from `_beginthreadex`, which sets up the C library for the thread.
typedef struct dz_thread_start {
    void (*entry)(uint8_t*);
    uint8_t* context;
    bool counted;
} dz_thread_start;

static unsigned __stdcall dz_thread_main(void* raw) {
    const dz_thread_start start = *(dz_thread_start*)raw;
    free(raw);
    dz_guard_stack(0);
    start.entry(start.context);
    dz_thread_statics_finish();
    if (start.counted) { dz_thread_uncounted(); }
    return 0;
}

static size_t dz_thread_begin(void (*entry)(uint8_t*), uint8_t* context, bool counted) {
    dz_thread_start* start = (dz_thread_start*)malloc(sizeof(dz_thread_start));
    if (start == NULL) { return 0; }
    start->entry = entry;
    start->context = context;
    start->counted = counted;
    if (counted) { dz_thread_counted(); }
    const uintptr_t handle = _beginthreadex(NULL, 0, &dz_thread_main, start, 0, NULL);
    if (handle == 0) {
        if (counted) { dz_thread_uncounted(); }
        free(start);
        return 0;
    }
    return (size_t)handle;
}

void dz_native_thread_join(size_t handle) {
#if DZ_PROFILE
    struct dz_prof_started* const thread = dz_prof_let_go(handle, true);
#endif
    WaitForSingleObject((HANDLE)handle, INFINITE);
    CloseHandle((HANDLE)handle);
#if DZ_PROFILE
    dz_prof_joined(thread);
#endif
}

void dz_native_thread_detach(size_t handle) {
#if DZ_PROFILE
    (void)dz_prof_let_go(handle, false);
#endif
    CloseHandle((HANDLE)handle);
}

// A thread's `#[thread_local]` statics are dropped as it ends (spec §7.7), by a fiber-local
// slot's callback, which Windows runs on the ending thread while its `_Thread_local` storage
// is still there. Not on the main thread, whose statics go with the others at exit.
static DWORD dz_thread_statics_slot = FLS_OUT_OF_INDEXES;
static INIT_ONCE dz_thread_statics_once = INIT_ONCE_STATIC_INIT;

static void NTAPI dz_thread_statics_end(void* data) {
    if (data == NULL) { return; }
    dz_thread_statics_drop();
    dz_thread_statics_finish();
}

static BOOL CALLBACK dz_thread_statics_slot_make(PINIT_ONCE once, void* parameter, void** context) {
    (void)once;
    (void)parameter;
    (void)context;
    dz_thread_statics_slot = FlsAlloc(&dz_thread_statics_end);
    if (dz_thread_statics_slot == FLS_OUT_OF_INDEXES) { abort(); }
    return TRUE;
}

void dz_thread_statics_register(void) {
    if (GetCurrentThreadId() == g_main_thread) { return; }
    InitOnceExecuteOnce(&dz_thread_statics_once, &dz_thread_statics_slot_make, NULL, NULL);
    if (FlsGetValue(dz_thread_statics_slot) == NULL) {
        FlsSetValue(dz_thread_statics_slot, (void*)1);
    }
}

// The same for a thread of the runtime's own, before it is counted as ended: a drop may use
// the program's other statics. A drop that builds another is given a few rounds, as POSIX
// gives a key's destructors.
static void dz_thread_statics_finish(void) {
    InitOnceExecuteOnce(&dz_thread_statics_once, &dz_thread_statics_slot_make, NULL, NULL);
    for (int i = 0; i < 4 && FlsGetValue(dz_thread_statics_slot) != NULL; ++i) {
        FlsSetValue(dz_thread_statics_slot, NULL);
        dz_thread_statics_drop();
    }
    dz_thread_rooms_free();
}
#else
#if defined(__linux__)
// Sleeps while `word` holds `seen`, or less: every caller looks again.
static void dz_wait_on(_Atomic uint32_t* word, uint32_t seen) {
    syscall(SYS_futex, (uint32_t*)word, FUTEX_WAIT_PRIVATE, seen, NULL, NULL, 0);
}

// Wakes one of `word`'s sleepers, or all, after it was changed.
static void dz_wake_on(_Atomic uint32_t* word, bool all) {
    syscall(SYS_futex, (uint32_t*)word, FUTEX_WAKE_PRIVATE, all ? INT32_MAX : 1, NULL, NULL, 0);
}
#else
// The same with no futex: macOS has one from 14.4 only, and a browser's is behind Emscripten's
// own `pthread_cond_t`. Yielding the core and looking again kept one busy for as long as a
// thread waited for work (T-0846). Each sleeper is in the list of its word's bucket, on its own
// stack, with a condition of its own, so waking one wakes no other. The word is looked at with
// the bucket locked, and changed before a waker locks it: no wake falls between the two.
typedef struct dz_waiter {
    _Atomic uint32_t* word;
    bool woken;
    struct dz_waiter* next;
    pthread_cond_t wake;
} dz_waiter;

typedef struct dz_wait_bucket {
    pthread_mutex_t lock;
    dz_waiter* first;
} dz_wait_bucket;

#define DZ_BUCKET { PTHREAD_MUTEX_INITIALIZER, NULL }
#define DZ_BUCKETS DZ_BUCKET, DZ_BUCKET, DZ_BUCKET, DZ_BUCKET
static dz_wait_bucket dz_wait_buckets[16] = { DZ_BUCKETS, DZ_BUCKETS, DZ_BUCKETS, DZ_BUCKETS };
#undef DZ_BUCKETS
#undef DZ_BUCKET

static dz_wait_bucket* dz_bucket_of(_Atomic uint32_t* word) {
    const uintptr_t at = (uintptr_t)word;
    return &dz_wait_buckets[((at >> 3) ^ (at >> 9)) % 16];
}

static void dz_wait_on(_Atomic uint32_t* word, uint32_t seen) {
    dz_wait_bucket* bucket = dz_bucket_of(word);
    pthread_mutex_lock(&bucket->lock);
    if (atomic_load_explicit(word, memory_order_relaxed) == seen) {
        dz_waiter me;
        me.word = word;
        me.woken = false;
        me.next = NULL;
        pthread_cond_init(&me.wake, NULL);
        // Last, so the first to sleep is the first woken.
        dz_waiter** at = &bucket->first;
        while (*at != NULL) { at = &(*at)->next; }
        *at = &me;
        while (!me.woken) { pthread_cond_wait(&me.wake, &bucket->lock); }
        pthread_cond_destroy(&me.wake);
    }
    pthread_mutex_unlock(&bucket->lock);
}

static void dz_wake_on(_Atomic uint32_t* word, bool all) {
    dz_wait_bucket* bucket = dz_bucket_of(word);
    pthread_mutex_lock(&bucket->lock);
    dz_waiter** at = &bucket->first;
    while (*at != NULL) {
        dz_waiter* w = *at;
        if (w->word != word) { at = &w->next; continue; }
        *at = w->next;
        w->woken = true;
        // With the lock held: the waiter, and its condition, are there until it is let go.
        pthread_cond_signal(&w->wake);
        if (!all) { break; }
    }
    pthread_mutex_unlock(&bucket->lock);
}
#endif

// `Mutex`'s lock: Drepper's three-state futex lock: 0 free, 1 held, 2 held with someone
// possibly waiting, so an unlock nobody waits for makes no system call.
void dz_native_mutex_lock(size_t* state) {
    _Atomic uint32_t* word = (_Atomic uint32_t*)(void*)state;
    uint32_t seen = 0;
    if (atomic_compare_exchange_strong_explicit(word, &seen, 1, memory_order_acquire,
                                                memory_order_relaxed)) {
        return;
    }
    if (seen != 2) { seen = atomic_exchange_explicit(word, 2, memory_order_acquire); }
    if (seen != 0 && dz_panic_may_hold()) {
        const uint64_t since = dz_native_monotonic_nanos();
        while (atomic_exchange_explicit(word, 2, memory_order_acquire) != 0) { dz_panic_try_again(since); }
        return;
    }
    while (seen != 0) {
        dz_wait_on(word, 2);
        seen = atomic_exchange_explicit(word, 2, memory_order_acquire);
    }
}

void dz_native_mutex_unlock(size_t* state) {
    _Atomic uint32_t* word = (_Atomic uint32_t*)(void*)state;
    if (atomic_exchange_explicit(word, 0, memory_order_release) == 2) { dz_wake_on(word, false); }
}

// Whether another thread had the lock: a shared region has lanes once enough have waited.
bool dz_native_mutex_lock_waited(size_t* state) {
    uint32_t seen = 0;
    if (atomic_compare_exchange_strong_explicit((_Atomic uint32_t*)(void*)state, &seen, 1,
                                                memory_order_acquire, memory_order_relaxed)) {
        return false;
    }
    dz_native_mutex_lock(state);
    return true;
}

// A channel's signal: a count of notifications. A waiter reads it while it holds the lock,
// lets the lock go and sleeps for as long as the count is unchanged, so a notify that comes
// between the two is not missed; every notify is made with the lock held. A wake with no
// notify is allowed, and the receiver looks at its queue again either way.
void dz_native_signal_wait(size_t* signal, size_t* lock) {
    _Atomic uint32_t* count = (_Atomic uint32_t*)(void*)signal;
    const uint32_t seen = atomic_load_explicit(count, memory_order_relaxed);
    dz_native_mutex_unlock(lock);
    dz_wait_on(count, seen);
    dz_native_mutex_lock(lock);
}

void dz_native_signal_notify(size_t* signal) {
    _Atomic uint32_t* count = (_Atomic uint32_t*)(void*)signal;
    atomic_fetch_add_explicit(count, 1, memory_order_relaxed);
    dz_wake_on(count, true);
}

// `spawn`'s thread: `entry(context)` on a new thread; 0 when none could start.
//
// A thread's stack guard (`dz_guard_stack`) is an alternate signal stack: memory, and a call
// to install it. Taking it down is a second call, needed only because the memory is freed
// next, and a thread that ends is rid of it anyway. So a thread that `join` is already
// waiting for leaves its guard up, through the drops of its thread-local statics and to its
// very end, and `join` frees the memory once the thread is gone: one call a thread, not two
// (T-0534). A thread that ends first, or is detached, takes its guard down as it ends, as
// before, since nothing may free the memory while it is still the thread's signal stack.
// `state` is who got there first: the thread's end, `join` or `detach`.
enum { DZ_THREAD_RUNNING, DZ_THREAD_JOINING, DZ_THREAD_DETACHED, DZ_THREAD_ENDED };
typedef struct dz_thread_handle {
    pthread_t id;
    void* guard;
    _Atomic int state;
} dz_thread_handle;
typedef struct dz_thread_start {
    void (*entry)(uint8_t*);
    uint8_t* context;
    dz_thread_handle* handle;
    bool counted;
} dz_thread_start;

static void* dz_thread_main(void* raw) {
    const dz_thread_start start = *(dz_thread_start*)raw;
    free(raw);
    dz_thread_handle* handle = start.handle;
    dz_guard_stack(dz_thread_stack_size());
    // Read by `join` after `pthread_join`, which orders it after this write.
    handle->guard = dz_guard_memory();
    start.entry(start.context);
    dz_thread_statics_finish();
    if (start.counted) { dz_thread_uncounted(); }
    switch (atomic_exchange_explicit(&handle->state, DZ_THREAD_ENDED, memory_order_acq_rel)) {
        case DZ_THREAD_JOINING: break; // `join` frees the guard and the handle.
        case DZ_THREAD_DETACHED:
            dz_unguard_stack();
            free(handle);
            break;
        default: dz_unguard_stack(); break; // `join` or `detach` frees the handle.
    }
    return NULL;
}

#if defined(__EMSCRIPTEN__)
// A page's threads run on a fixed set of Web Workers (T-0503). A detached thread gives its
// worker back by a message to the page's main thread, read only when `main` yields to the
// browser, so a loop that drops running threads and never yields would use up every worker.
// A dropped thread is kept here instead, and joined by the next `thread_start` once it has
// ended: a join gives the worker back at once.
static pthread_mutex_t dz_web_dropped_lock = PTHREAD_MUTEX_INITIALIZER;
static size_t* dz_web_dropped = NULL;
static size_t dz_web_dropped_count = 0;
static size_t dz_web_dropped_room = 0;

void dz_native_thread_join(size_t raw);

static void dz_web_reap(void) {
    pthread_mutex_lock(&dz_web_dropped_lock);
    size_t kept = 0;
    for (size_t i = 0; i < dz_web_dropped_count; ++i) {
        dz_thread_handle* handle = (dz_thread_handle*)dz_web_dropped[i];
        if (atomic_load_explicit(&handle->state, memory_order_acquire) == DZ_THREAD_ENDED) {
            dz_native_thread_join(dz_web_dropped[i]);
        } else {
            dz_web_dropped[kept++] = dz_web_dropped[i];
        }
    }
    dz_web_dropped_count = kept;
    pthread_mutex_unlock(&dz_web_dropped_lock);
}

static bool dz_web_drop(size_t raw) {
    pthread_mutex_lock(&dz_web_dropped_lock);
    if (dz_web_dropped_count == dz_web_dropped_room) {
        const size_t room = dz_web_dropped_room == 0 ? 16 : dz_web_dropped_room * 2;
        size_t* grown = (size_t*)realloc(dz_web_dropped, room * sizeof(size_t));
        if (grown == NULL) {
            pthread_mutex_unlock(&dz_web_dropped_lock);
            return false;
        }
        dz_web_dropped = grown;
        dz_web_dropped_room = room;
    }
    dz_web_dropped[dz_web_dropped_count++] = raw;
    pthread_mutex_unlock(&dz_web_dropped_lock);
    return true;
}
#endif

static size_t dz_thread_begin(void (*entry)(uint8_t*), uint8_t* context, bool counted) {
#if defined(__EMSCRIPTEN__)
    dz_web_reap();
#endif
    dz_thread_start* start = (dz_thread_start*)malloc(sizeof(dz_thread_start));
    dz_thread_handle* handle = (dz_thread_handle*)malloc(sizeof(dz_thread_handle));
    if (start == NULL || handle == NULL) {
        free(start);
        free(handle);
        return 0;
    }
    handle->guard = NULL;
    atomic_init(&handle->state, DZ_THREAD_RUNNING);
    start->entry = entry;
    start->context = context;
    start->handle = handle;
    start->counted = counted;
    if (counted) { dz_thread_counted(); }
    if (pthread_create(&handle->id, NULL, &dz_thread_main, start) != 0) {
        if (counted) { dz_thread_uncounted(); }
        free(start);
        free(handle);
        return 0;
    }
    return (size_t)handle;
}

void dz_native_thread_join(size_t raw) {
#if DZ_PROFILE
    struct dz_prof_started* const thread = dz_prof_let_go(raw, true);
#endif
    dz_thread_handle* handle = (dz_thread_handle*)raw;
    const int was =
        atomic_exchange_explicit(&handle->state, DZ_THREAD_JOINING, memory_order_acq_rel);
    pthread_join(handle->id, NULL);
    // Still running when marked, so it left its guard up; it is gone now.
    if (was == DZ_THREAD_RUNNING) { free(handle->guard); }
    free(handle);
#if DZ_PROFILE
    dz_prof_joined(thread);
#endif
}

void dz_native_thread_detach(size_t raw) {
#if DZ_PROFILE
    (void)dz_prof_let_go(raw, false);
#endif
#if defined(__EMSCRIPTEN__)
    if (dz_web_drop(raw)) { return; }
#endif
    dz_thread_handle* handle = (dz_thread_handle*)raw;
    pthread_detach(handle->id);
    // A thread still running frees the handle as it ends.
    if (atomic_exchange_explicit(&handle->state, DZ_THREAD_DETACHED, memory_order_acq_rel) ==
        DZ_THREAD_ENDED) {
        free(handle);
    }
}

// A thread's `#[thread_local]` statics are dropped as it ends (spec §7.7), by a key's
// destructor, which POSIX runs on every thread but the main one; the main thread's are
// dropped with the other statics at exit.
static void dz_thread_statics_end(void* unused) {
    (void)unused;
    dz_thread_statics_drop();
    dz_thread_statics_finish();
}

#if defined(__APPLE__)
// On macOS a thread's `_Thread_local` storage is freed by a key of dyld's own, made before
// any of ours, so a key's destructor would find the statics fresh, never built, and drop
// nothing. `_tlv_atexit` runs before that storage goes, as a C++ `thread_local`'s
// destructor does. The main thread's are dropped at exit, as elsewhere.
extern void _tlv_atexit(void (*fn)(void*), void* arg);
static _Thread_local bool dz_thread_statics_registered;

void dz_thread_statics_register(void) {
    if (!dz_thread_statics_registered && !pthread_main_np()) {
        dz_thread_statics_registered = true;
        _tlv_atexit(&dz_thread_statics_end, NULL);
    }
}

// The same for a thread of the runtime's own, before it is counted as ended: a drop may use
// the program's other statics. A drop that builds another is given a few rounds, as POSIX
// gives a key's destructors. What `_tlv_atexit` runs after finds nothing left.
static void dz_thread_statics_finish(void) {
    for (int i = 0; i < 4 && dz_thread_statics_registered; ++i) {
        dz_thread_statics_registered = false;
        dz_thread_statics_drop();
    }
    dz_thread_rooms_free();
}
#else
static pthread_key_t dz_thread_statics_key;
static pthread_once_t dz_thread_statics_once = PTHREAD_ONCE_INIT;

static void dz_thread_statics_key_make(void) {
    if (pthread_key_create(&dz_thread_statics_key, &dz_thread_statics_end) != 0) { abort(); }
}

void dz_thread_statics_register(void) {
    pthread_once(&dz_thread_statics_once, &dz_thread_statics_key_make);
    if (pthread_getspecific(dz_thread_statics_key) == NULL) {
        pthread_setspecific(dz_thread_statics_key, (void*)1);
    }
}

// The same for a thread of the runtime's own, before it is counted as ended: a drop may use
// the program's other statics. A drop that builds another is given a few rounds, as POSIX
// gives a key's destructors.
static void dz_thread_statics_finish(void) {
    pthread_once(&dz_thread_statics_once, &dz_thread_statics_key_make);
    for (int i = 0; i < 4 && pthread_getspecific(dz_thread_statics_key) != NULL; ++i) {
        pthread_setspecific(dz_thread_statics_key, NULL);
        dz_thread_statics_drop();
    }
    dz_thread_rooms_free();
}
#endif
#endif

size_t dz_native_thread_start(void (*entry)(uint8_t*), uint8_t* context) {
#if DZ_PROFILE
    return dz_prof_thread_begin(entry, context, true);
#else
    return dz_thread_begin(entry, context, true);
#endif
}

// 0 not run, 1 running, 2 done. A thread that finds it running yields until it is done: what
// it waits for is one fill of a table, run once a program.
void dz_run_once(int* state, void (*fill)(void)) {
    _Atomic int* s = (_Atomic int*)(void*)state;
    if (atomic_load_explicit(s, memory_order_acquire) == 2) { return; }
    int expected = 0;
    if (atomic_compare_exchange_strong_explicit(s, &expected, 1, memory_order_acquire,
                                                memory_order_acquire)) {
        fill();
        atomic_store_explicit(s, 2, memory_order_release);
        return;
    }
    while (atomic_load_explicit(s, memory_order_acquire) != 2) {
#if defined(_WIN32)
        SwitchToThread();
#else
        sched_yield();
#endif
    }
}

