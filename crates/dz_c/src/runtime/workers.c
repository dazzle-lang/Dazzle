// --- the workers: `parallel { … }` (spec §22.3) -----------------------------------------
//
// The C++ shim's pool, in C: a pool of threads that stays, started by the first block with
// more than one call, one worker per core but the one the block's own thread runs on, and
// stopped at exit. A block's jobs are a group on the block thread's stack: its first runs
// there, the rest are queued for the workers, and the block's thread then runs what no
// worker has taken of its own group (never another group's, whose job could wait on a lock
// this thread holds) and waits for the rest. One lock guards it all.
typedef struct dz_job_group {
    dz_parallel_job* jobs;
    size_t count;
    size_t next;                  // the first job no thread has taken
    size_t left;                  // the jobs not finished, the first included
    struct dz_job_group* queued;  // the group after this one, while it has jobs to take
} dz_job_group;

#if defined(_WIN32)
typedef CONDITION_VARIABLE dz_pool_signal;
static SRWLOCK dz_pool_lock = SRWLOCK_INIT;
static dz_pool_signal dz_pool_work = CONDITION_VARIABLE_INIT;
static dz_pool_signal dz_pool_done = CONDITION_VARIABLE_INIT;

static void dz_pool_acquire(void) { AcquireSRWLockExclusive(&dz_pool_lock); }
static void dz_pool_release(void) { ReleaseSRWLockExclusive(&dz_pool_lock); }
static void dz_pool_wait(dz_pool_signal* s) { SleepConditionVariableSRW(s, &dz_pool_lock, INFINITE, 0); }
static void dz_pool_wake_one(dz_pool_signal* s) { WakeConditionVariable(s); }
static void dz_pool_wake_all(dz_pool_signal* s) { WakeAllConditionVariable(s); }

static size_t dz_core_count(void) {
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    return info.dwNumberOfProcessors > 0 ? (size_t)info.dwNumberOfProcessors : 1;
}
#else
typedef pthread_cond_t dz_pool_signal;
static pthread_mutex_t dz_pool_lock = PTHREAD_MUTEX_INITIALIZER;
static dz_pool_signal dz_pool_work = PTHREAD_COND_INITIALIZER;
static dz_pool_signal dz_pool_done = PTHREAD_COND_INITIALIZER;

static void dz_pool_acquire(void) { pthread_mutex_lock(&dz_pool_lock); }
static void dz_pool_release(void) { pthread_mutex_unlock(&dz_pool_lock); }
static void dz_pool_wait(dz_pool_signal* s) { pthread_cond_wait(s, &dz_pool_lock); }
static void dz_pool_wake_one(dz_pool_signal* s) { pthread_cond_signal(s); }
static void dz_pool_wake_all(dz_pool_signal* s) { pthread_cond_broadcast(s); }

static size_t dz_core_count(void) {
    const long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? (size_t)n : 1;
}
#endif
static dz_job_group* dz_pool_queue = NULL;
static size_t* dz_pool_handles = NULL;
static size_t dz_pool_workers = 0;
static size_t dz_pool_open = 0;
static bool dz_pool_started = false;
static bool dz_pool_stopping = false;
// A library's pool is stopped by its shutdown and not at exit: a shared library's exit
// handlers run as it is unloaded, when Windows has ended the workers already.
static bool dz_in_library = false;

static dz_parallel_job dz_pool_take(dz_job_group* group) {
    const dz_parallel_job job = group->jobs[group->next++];
    if (group->next == group->count) {
        dz_job_group** link = &dz_pool_queue;
        while (*link != NULL && *link != group) { link = &(*link)->queued; }
        if (*link == group) { *link = group->queued; }
        group->queued = NULL;
    }
    return job;
}

// A job starts with AVX-512's upper registers, zmm16 to zmm31, zeroed. glibc's `memset` and
// `memcpy` use them on a CPU that has them, and a register written stays allocated in the
// physical register file, which a core's two hardware threads share, until an instruction
// that zeroes it frees it; a context switch frees them too, so a thread that never sleeps
// keeps them. On a Zen 4, `nbody`'s block thread, which ran glibc's copies between steps
// and is the last to finish, ran its part 13% slower than a worker, and slowed the worker
// beside it as much: the step waited on both, and the C output took 1.07 of the C++
// output's time, whose `std::thread`s are new each step. Zeroed, 0.97. `vzeroupper` clears
// zmm0 to zmm15 only, and did nothing here. x86-64 through GCC or Clang only, where it is
// written; TCC's assembler has no AVX-512, and MSVC no inline assembly. Not on Windows, where
// `__builtin_cpu_supports` needs compiler-rt, which an MSVC-style link does not bring, and
// glibc's copies are not what the program calls.
#if defined(__x86_64__) && (defined(__GNUC__) || defined(__clang__)) && !defined(__TINYC__) \
    && !defined(_WIN32)
__attribute__((target("avx512f"))) static void dz_upper_vectors_zero(void) {
    __asm__ volatile(
        "vpxord %zmm16, %zmm16, %zmm16\n\tvpxord %zmm17, %zmm17, %zmm17\n\t"
        "vpxord %zmm18, %zmm18, %zmm18\n\tvpxord %zmm19, %zmm19, %zmm19\n\t"
        "vpxord %zmm20, %zmm20, %zmm20\n\tvpxord %zmm21, %zmm21, %zmm21\n\t"
        "vpxord %zmm22, %zmm22, %zmm22\n\tvpxord %zmm23, %zmm23, %zmm23\n\t"
        "vpxord %zmm24, %zmm24, %zmm24\n\tvpxord %zmm25, %zmm25, %zmm25\n\t"
        "vpxord %zmm26, %zmm26, %zmm26\n\tvpxord %zmm27, %zmm27, %zmm27\n\t"
        "vpxord %zmm28, %zmm28, %zmm28\n\tvpxord %zmm29, %zmm29, %zmm29\n\t"
        "vpxord %zmm30, %zmm30, %zmm30\n\tvpxord %zmm31, %zmm31, %zmm31");
}
// Whether the CPU and the system have AVX-512, asked once, under the pool's lock.
static int dz_pool_avx512 = -1;
#define DZ_JOB_START()                                                                       \
    do {                                                                                     \
        if (dz_pool_avx512) { dz_upper_vectors_zero(); }                                     \
    } while (0)
#define DZ_POOL_ASK_AVX512()                                                                 \
    do {                                                                                     \
        if (dz_pool_avx512 < 0) { dz_pool_avx512 = __builtin_cpu_supports("avx512f") != 0; } \
    } while (0)
#else
#define DZ_JOB_START() ((void)0)
#define DZ_POOL_ASK_AVX512() ((void)0)
#endif

// Runs a job taken under the lock, and counts it finished; the lock is held again after.
static void dz_pool_run(dz_job_group* group, dz_parallel_job job) {
    dz_pool_release();
    DZ_JOB_START();
    job.run(job.context);
    dz_pool_acquire();
    if (--group->left == 0) { dz_pool_wake_all(&dz_pool_done); }
}

static void dz_pool_worker(uint8_t* unused) {
    (void)unused;
    dz_pool_acquire();
    for (;;) {
        while (dz_pool_queue == NULL && !dz_pool_stopping) {
            dz_pool_wait(&dz_pool_work);
        }
        if (dz_pool_queue == NULL) { break; }
        dz_job_group* group = dz_pool_queue;
        dz_pool_run(group, dz_pool_take(group));
    }
    dz_pool_release();
}

// At exit, so a worker's `#[thread_local]` statics are dropped as its thread ends, before
// the process's statics. Only an idle pool is stopped: from `exit` inside a block, a worker
// may be waiting on something that never comes, and the process ends around it.
static void dz_pool_stop(void) {
    dz_pool_acquire();
    if (dz_pool_open > 0 || dz_pool_stopping) {
        dz_pool_release();
        return;
    }
    dz_pool_stopping = true;
    dz_pool_wake_all(&dz_pool_work);
    dz_pool_release();
    for (size_t i = 0; i < dz_pool_workers; ++i) { dz_native_thread_join(dz_pool_handles[i]); }
    free(dz_pool_handles);
    dz_pool_handles = NULL;
    dz_pool_workers = 0;
}

// The workers are not counted among the threads running, as they hold nothing of the
// program's between blocks. One still in a block, which `exit` was called inside, may.
bool dz_statics_unused(void) {
    if (atomic_load_explicit(&dz_threads_running, memory_order_acquire) != 0) { return false; }
    dz_pool_acquire();
    const bool idle = dz_pool_open == 0;
    dz_pool_release();
    return idle;
}

// A library is set up on whichever thread the program calls it from, which is the one its
// statics belong to. The process stays the program's: its handlers, its folder and its
// arguments are not touched.
void dz_library_start(void) {
    dz_in_library = true;
#if defined(_WIN32)
    g_main_thread = GetCurrentThreadId();
#endif
}

void dz_library_stop(void) { dz_pool_stop(); }

// Under the lock: the workers there are, started the first time; none once stopping, or if
// no thread could start, and then a block runs every job on its own thread, in order.
static size_t dz_pool_start(void) {
    if (dz_pool_started) { return dz_pool_stopping ? 0 : dz_pool_workers; }
    dz_pool_started = true;
    const size_t wanted = dz_core_count() - 1;
    if (wanted == 0) { return 0; }
    dz_pool_handles = (size_t*)calloc(wanted, sizeof(size_t));
    if (dz_pool_handles == NULL) { return 0; }
    for (size_t i = 0; i < wanted; ++i) {
#if DZ_PROFILE
        const size_t handle = dz_prof_thread_begin(&dz_pool_worker, NULL, false);
#else
        const size_t handle = dz_thread_begin(&dz_pool_worker, NULL, false);
#endif
        if (handle == 0) { break; }
        dz_pool_handles[dz_pool_workers++] = handle;
    }
    if (!dz_in_library) { atexit(&dz_pool_stop); }
    return dz_pool_workers;
}

static void dz_parallel_run_all(dz_parallel_job* jobs, size_t count) {
    if (count == 0) { return; }
    if (count == 1) {
        jobs[0].run(jobs[0].context);
        return;
    }
#if DZ_PROFILE
    // The block's line, which the first job, run on this thread, moves on from.
    dz_prof_site* const at = dz_prof_at;
#endif
    dz_job_group group = {jobs, count, 1, count, NULL};
    dz_pool_acquire();
    DZ_POOL_ASK_AVX512();
    const size_t workers = dz_pool_start();
    if (workers > 0) {
        dz_job_group** link = &dz_pool_queue;
        while (*link != NULL) { link = &(*link)->queued; }
        *link = &group;
        ++dz_pool_open;
        const size_t wake = count - 1 < workers ? count - 1 : workers;
        for (size_t i = 0; i < wake; ++i) { dz_pool_wake_one(&dz_pool_work); }
    }
    dz_pool_run(&group, jobs[0]);
    while (group.next < group.count) { dz_pool_run(&group, dz_pool_take(&group)); }
#if DZ_PROFILE
    const bool waited = group.left > 0;
    const uint64_t since = dz_prof_ticks();
#endif
    while (group.left > 0) { dz_pool_wait(&dz_pool_done); }
#if DZ_PROFILE
    dz_prof_block_waited(at, waited, dz_prof_ticks() - since);
#endif
    if (workers > 0) { --dz_pool_open; }
    dz_pool_release();
}

// `parallel(n) { … }` (spec §22.3): as many jobs as threads may run, each of which runs the
// block's calls one after another until none is left. The first is this thread's, as the
// block's first call is.
typedef struct dz_parallel_turns {
    dz_parallel_job* jobs;
    size_t count;
    atomic_size_t next;  // the first call no thread has taken
} dz_parallel_turns;

static void dz_parallel_take_turns(void* raw) {
    dz_parallel_turns* turns = (dz_parallel_turns*)raw;
    for (;;) {
        const size_t i = atomic_fetch_add_explicit(&turns->next, 1, memory_order_relaxed);
        if (i >= turns->count) { return; }
        turns->jobs[i].run(turns->jobs[i].context);
    }
}

static void dz_parallel_take_first(void* raw) {
    dz_parallel_turns* turns = (dz_parallel_turns*)raw;
    turns->jobs[0].run(turns->jobs[0].context);
    dz_parallel_take_turns(raw);
}

void dz_native_parallel_run(dz_parallel_job* jobs, size_t count, uint64_t at_most) {
    dz_parallel_job* threads = NULL;
    if (at_most > 1 && at_most < count) {
        threads = (dz_parallel_job*)calloc((size_t)at_most, sizeof(dz_parallel_job));
    } else if (at_most != 1) {
        dz_parallel_run_all(jobs, count);
        return;
    }
    // One thread, or no memory to say who runs what: every call here, in order.
    if (threads == NULL) {
        for (size_t i = 0; i < count; ++i) { jobs[i].run(jobs[i].context); }
        return;
    }
    dz_parallel_turns turns;
    turns.jobs = jobs;
    turns.count = count;
    atomic_init(&turns.next, 1);
    for (size_t i = 0; i < (size_t)at_most; ++i) {
        threads[i].run = i == 0 ? &dz_parallel_take_first : &dz_parallel_take_turns;
        threads[i].context = &turns;
    }
    dz_parallel_run_all(threads, (size_t)at_most);
    free(threads);
}

// `parallel for` (spec §22.3): one range of passes per core, cut in order and as even as a
// division makes them, each a job of `dz_native_parallel_run`, so the loop's thread and
// every worker walks one; as the C++ shim's `parallel_range`. `parallel(n) for` cuts no more
// ranges than the threads it may use.
typedef struct dz_parallel_part {
    void (*run)(void*, size_t, size_t);
    void* context;
    size_t lo;
    size_t hi;
} dz_parallel_part;

static void dz_run_parallel_part(void* raw) {
    dz_parallel_part* part = (dz_parallel_part*)raw;
    part->run(part->context, part->lo, part->hi);
}

// How many ranges `count` passes are cut into: none for no passes.
size_t dz_native_parallel_ranges(size_t count, uint64_t at_most) {
    size_t parts = dz_core_count();
    if (at_most != 0 && at_most < parts) { parts = (size_t)at_most; }
    return parts > count ? count : parts;
}

// Range `part` of `parts`, on this thread: the loop in a `parallel for … into`.
void dz_parallel_one(size_t count, void (*run)(void*, size_t, size_t), void* context, size_t part, size_t parts) {
    const size_t each = count / parts;
    const size_t extra = count % parts;
    const size_t lo = part * each + (part < extra ? part : extra);
    run(context, lo, lo + each + (part < extra ? 1 : 0));
}

void dz_parallel_range(size_t count, void (*run)(void*, size_t, size_t), void* context, uint64_t at_most) {
    if (count == 0) { return; }
    const size_t parts = dz_native_parallel_ranges(count, at_most);
    dz_parallel_part* ranges = NULL;
    dz_parallel_job* jobs = NULL;
    if (parts > 1) {
        ranges = (dz_parallel_part*)calloc(parts, sizeof(dz_parallel_part));
        jobs = (dz_parallel_job*)calloc(parts, sizeof(dz_parallel_job));
    }
    // One core, or no memory to say how to split: every pass here, in order, which is what
    // the loop does whatever the split.
    if (ranges == NULL || jobs == NULL) {
        free(ranges);
        free(jobs);
        run(context, 0, count);
        return;
    }
    const size_t each = count / parts;
    const size_t extra = count % parts;
    size_t lo = 0;
    for (size_t i = 0; i < parts; ++i) {
        const size_t hi = lo + each + (i < extra ? 1 : 0);
        ranges[i].run = run;
        ranges[i].context = context;
        ranges[i].lo = lo;
        ranges[i].hi = hi;
        jobs[i].run = &dz_run_parallel_part;
        jobs[i].context = &ranges[i];
        lo = hi;
    }
    dz_parallel_run_all(jobs, parts);
    free(jobs);
    free(ranges);
}

