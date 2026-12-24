#if defined(_WIN32)
// The clocks (spec §14.4): the performance counter, which is what the C++ shim's
// `steady_clock` reads on Windows, and the system time to the 100 nanoseconds it keeps.
uint64_t dz_native_monotonic_nanos(void) {
    static LARGE_INTEGER frequency;
    if (frequency.QuadPart == 0) { QueryPerformanceFrequency(&frequency); }
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    const uint64_t f = (uint64_t)frequency.QuadPart, c = (uint64_t)now.QuadPart;
    // Whole seconds and the rest apart, so the product never overflows.
    return c / f * 1000000000u + c % f * 1000000000u / f;
}

uint64_t dz_native_unix_nanos(void) {
    FILETIME t;
    GetSystemTimePreciseAsFileTime(&t);
    const uint64_t ticks = ((uint64_t)t.dwHighDateTime << 32) | t.dwLowDateTime;
    const uint64_t epoch = 116444736000000000ull;
    return ticks < epoch ? 0 : (ticks - epoch) * 100;
}

// Whole milliseconds, rounded up, so a sleep is never shorter than asked; as the C++ shim's.
void dz_native_sleep_nanos(uint64_t nanos) {
    const uint64_t ms = nanos / 1000000 + (nanos % 1000000 != 0 ? 1 : 0);
    Sleep(ms > 0xFFFFFFFEull ? 0xFFFFFFFEul : (DWORD)ms);
}

// Pages from the system, for the region stack (D-0156): address space reserved, then committed as it
// is used, and released whole; reservations come in units of the allocation granularity.
//
// A reservation is a placeholder where Windows has them (Windows 10 1803 and later). A commit
// splits the pages it asks for out of the placeholder and replaces them with an allocation
// reserved and committed in one call, a piece; a decommit gives the pieces inside its range
// back as placeholders and joins those into one. On Windows 10 the first touch of a page
// committed into a range reserved before costs about 1.9 µs, and of a page in a piece about
// 0.85, near what `malloc`'s cost: `json`'s parse faulted 26,000 of the first kind, fewer
// than 0.4's 32,000 of `malloc`'s, and was 23 ms slower (T-0509). Most of the difference is
// that pages written in order in a piece, past its first 64 KiB, come in whole aligned 64 KiB
// at a fault; so a piece being filled may hold up to 15 pages beyond the last one written,
// already committed (`ecs_frames`' eight growing slots, 79 pages). No call to the system takes
// more than one piece, so the natives below walk their range a piece at a time; to the pool it
// is still one reservation. Without placeholders, or where reserving one fails, a reservation
// is a plain one, which the walks take as a placeholder that will not split.
#ifndef MEM_RESERVE_PLACEHOLDER
#define MEM_RESERVE_PLACEHOLDER 0x00040000
#endif
#ifndef MEM_REPLACE_PLACEHOLDER
#define MEM_REPLACE_PLACEHOLDER 0x00004000
#endif
#ifndef MEM_COALESCE_PLACEHOLDERS
#define MEM_COALESCE_PLACEHOLDERS 0x00000001
#endif
#ifndef MEM_PRESERVE_PLACEHOLDER
#define MEM_PRESERVE_PLACEHOLDER 0x00000002
#endif
// `VirtualAlloc2` and `QueryVirtualMemoryInformation`, found as the program runs: Windows before
// 1803 lacks the first, and the headers of TCC and of older MinGW declare neither. No extended
// parameter is passed. The query reads the allocation that holds an address, in under a
// microsecond, where `VirtualQuery` walks the page tables of the run of pages it reports: 5 µs
// on a 1 MiB piece, 1.3 ms on 128 MiB committed in a plain reservation (T-0509).
typedef PVOID (WINAPI* dz_pages_alloc2_fn)(HANDLE, PVOID, SIZE_T, ULONG, ULONG, void*, ULONG);
typedef BOOL (WINAPI* dz_pages_query_fn)(HANDLE, const void*, int, void*, SIZE_T, SIZE_T*);
// What the query gives, `WIN32_MEMORY_REGION_INFORMATION`: an allocation, whole.
typedef struct {
    void* base;
    ULONG protect;
    ULONG flags;
    SIZE_T size;
    SIZE_T committed;
} dz_pages_allocation;
static dz_pages_alloc2_fn dz_pages_alloc2;
static dz_pages_query_fn dz_pages_query;
static INIT_ONCE dz_pages_find_once = INIT_ONCE_STATIC_INIT;

static BOOL CALLBACK dz_pages_find(PINIT_ONCE once, void* parameter, void** context) {
    (void)once;
    (void)parameter;
    (void)context;
    HMODULE kernel = GetModuleHandleA("kernelbase.dll");
    if (kernel == NULL) { return TRUE; }
    // Through `void (*)(void)`, which a function pointer is cast to and from without a warning.
    const dz_pages_alloc2_fn alloc2 = (dz_pages_alloc2_fn)(void (*)(void))GetProcAddress(kernel, "VirtualAlloc2");
    const dz_pages_query_fn query = (dz_pages_query_fn)(void (*)(void))GetProcAddress(kernel, "QueryVirtualMemoryInformation");
    if (alloc2 != NULL && query != NULL) {
        dz_pages_alloc2 = alloc2;
        dz_pages_query = query;
    }
    return TRUE;
}

// `VirtualAlloc2`, or null where there are no placeholders.
static dz_pages_alloc2_fn dz_pages_placeholders(void) {
    InitOnceExecuteOnce(&dz_pages_find_once, &dz_pages_find, NULL, NULL);
    return dz_pages_alloc2;
}

// The allocation that holds `at`, a piece, a placeholder or a plain reservation, and its end;
// false where there is none. Only where there are placeholders (`dz_pages_placeholders`).
static bool dz_pages_allocation_at(uint8_t* at, dz_pages_allocation* a, uint8_t** end) {
    if (!dz_pages_query(GetCurrentProcess(), at, 0, a, sizeof *a, NULL)) { return false; }
    *end = (uint8_t*)a->base + a->size;
    return *end > at;
}

// The `count` placeholders that make up `[from, to)` joined into one, so that a commit there
// later splits one placeholder rather than many. Windows joins two or more, never one.
static void dz_pages_join(uint8_t* from, uint8_t* to, size_t count) {
    if (count >= 2) { VirtualFree(from, (size_t)(to - from), MEM_RELEASE | MEM_COALESCE_PLACEHOLDERS); }
}

static uint8_t* dz_pages_map(size_t size) {
    const dz_pages_alloc2_fn alloc2 = dz_pages_placeholders();
    void* p = NULL;
    if (alloc2 != NULL) { p = alloc2(NULL, NULL, size, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, PAGE_NOACCESS, NULL, 0); }
    if (p == NULL) { p = VirtualAlloc(NULL, size, MEM_RESERVE, PAGE_NOACCESS); }
    return (uint8_t*)p;
}

// What is committed already stays as it is.
bool dz_native_pages_commit(uint8_t* p, size_t size) {
    const dz_pages_alloc2_fn alloc2 = dz_pages_placeholders();
    if (alloc2 == NULL) { return VirtualAlloc(p, size, MEM_COMMIT, PAGE_READWRITE) != NULL; }
    uint8_t* const end = p + size;
    for (uint8_t* at = p; at < end;) {
        dz_pages_allocation a;
        uint8_t* a_end;
        if (!dz_pages_allocation_at(at, &a, &a_end)) { return false; }
        uint8_t* const to = a_end < end ? a_end : end;
        const size_t n = (size_t)(to - at);
        bool done;
        if (a.protect == PAGE_READWRITE) {
            // A piece, whose pages in the range a trim may have decommitted.
            done = a.committed == a.size;
        } else {
            // A placeholder: `[at, to)` split out of it, unless that is all of it, and replaced
            // by a piece.
            const bool whole = (uint8_t*)a.base == at && to == a_end;
            done = (whole || VirtualFree(at, n, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER))
                && alloc2(NULL, at, n, MEM_RESERVE | MEM_COMMIT | MEM_REPLACE_PLACEHOLDER, PAGE_READWRITE, NULL, 0) != NULL;
        }
        // A piece's decommitted pages, or a plain reservation's, committed where they are.
        if (!done && VirtualAlloc(at, n, MEM_COMMIT, PAGE_READWRITE) == NULL) { return false; }
        at = to;
    }
    return true;
}

// Every piece and placeholder in the range released, each an allocation of its own.
static void dz_pages_unmap(uint8_t* p, size_t size) {
    if (dz_pages_placeholders() == NULL) {
        VirtualFree(p, 0, MEM_RELEASE);
        return;
    }
    uint8_t* const end = p + size;
    for (uint8_t* at = p; at < end;) {
        dz_pages_allocation a;
        uint8_t* a_end;
        if (!dz_pages_allocation_at(at, &a, &a_end) || (uint8_t*)a.base != at) { return; }
        VirtualFree(at, 0, MEM_RELEASE);
        at = a_end;
    }
}
static SRWLOCK dz_pages_lock = SRWLOCK_INIT;
static void dz_pages_acquire(void) { AcquireSRWLockExclusive(&dz_pages_lock); }
static void dz_pages_release_lock(void) { ReleaseSRWLockExclusive(&dz_pages_lock); }

// The range stays reserved. A piece inside it goes back whole, as a placeholder, which a
// commit replaces with a piece again: a piece's own pages decommitted and committed again
// fault as slowly as a plain reservation's. One that sticks out of the range, as a trim's
// first piece may, has its pages in the range decommitted where they are.
void dz_native_pages_decommit(uint8_t* p, size_t size) {
    if (dz_pages_placeholders() == NULL) {
        VirtualFree(p, size, MEM_DECOMMIT);
        return;
    }
    uint8_t* const end = p + size;
    // The placeholders inside the range that the walk has made or met since the last piece
    // it kept: where they start and end, and how many there are.
    uint8_t* run = p;
    uint8_t* run_end = p;
    size_t runs = 0;
    for (uint8_t* at = p; at < end;) {
        dz_pages_allocation a;
        uint8_t* a_end;
        if (!dz_pages_allocation_at(at, &a, &a_end)) { break; }
        uint8_t* const to = a_end < end ? a_end : end;
        const bool inside = (uint8_t*)a.base == at && a_end <= end;
        bool placeholder;
        if (a.protect == PAGE_READWRITE) {
            placeholder = inside && VirtualFree(at, a.size, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
        } else {
            placeholder = inside && a.committed == 0;
        }
        if (placeholder) {
            if (runs == 0) { run = at; }
            run_end = to;
            ++runs;
        } else {
            if (a.committed != 0) { VirtualFree(at, (size_t)(to - at), MEM_DECOMMIT); }
            dz_pages_join(run, run_end, runs);
            runs = 0;
        }
        at = to;
    }
    dz_pages_join(run, run_end, runs);
}
// The pages stay committed, so nothing has to commit them again before they are used. A range
// across pieces, which one call cannot take, goes a piece at a time.
void dz_native_pages_discard(uint8_t* p, size_t size) {
    if (DiscardVirtualMemory(p, size) == 0 || dz_pages_placeholders() == NULL) { return; }
    uint8_t* const end = p + size;
    for (uint8_t* at = p; at < end;) {
        dz_pages_allocation a;
        uint8_t* a_end;
        if (!dz_pages_allocation_at(at, &a, &a_end)) { return; }
        uint8_t* const to = a_end < end ? a_end : end;
        if (a.committed != 0) { DiscardVirtualMemory(at, (size_t)(to - at)); }
        at = to;
    }
}
// Nothing to do: a discarded page is used again by writing to it (T-0482 is macOS's).
void dz_native_pages_reuse(uint8_t* p, size_t size) {
    (void)p;
    (void)size;
}
// Nothing to do: Windows gives a process large pages only when it asks for them.
void dz_native_pages_small(uint8_t* p, size_t size) {
    (void)p;
    (void)size;
}
size_t dz_native_pages_granularity(void) {
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    return info.dwAllocationGranularity;
}
#else
// The clocks (spec §14.4): POSIX's, as the C++ shim's are on Linux and macOS.
uint64_t dz_native_monotonic_nanos(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

uint64_t dz_native_unix_nanos(void) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    return t.tv_sec < 0 ? 0 : (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}

void dz_native_sleep_nanos(uint64_t nanos) {
    struct timespec t = {(time_t)(nanos / 1000000000u), (long)(nanos % 1000000000u)};
    while (nanosleep(&t, &t) != 0 && errno == EINTR) {
    }
}

// Pages from the system, for the region stack (D-0156). Mapped readable and writable at once, without
// reserving swap: a page costs memory only once it is touched, so committing is nothing.
// Which part has small pages is the pool's to say (`pages_small`, `SCOPE_SMALL_PAGES`).
static uint8_t* dz_pages_map(size_t size) {
    void* p = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
    return p == MAP_FAILED ? NULL : (uint8_t*)p;
}
// Giving pages back (T-0482). Linux frees them at `MADV_DONTNEED`, and touching them again
// maps fresh zeroed pages. macOS takes `MADV_DONTNEED` as a hint that only deactivates them:
// they stay resident, and counted against the process, until the system wants the memory.
// There they are made reusable, as Apple's malloc and Chromium's PartitionAlloc give pages
// back: `MADV_FREE_REUSABLE` takes them out of the process's footprint at once, and
// `MADV_FREE_REUSE` puts them back in before they are used again (`pages_commit`,
// `pages_reuse`). Their contents may be kept or lost; a page written to before the system
// takes it is kept. It fails on a range the kernel will not make reusable, where
// `MADV_DONTNEED` is still the hint it was. A page of the web has nowhere to give them: its memory
// only grows, and Emscripten answers `madvise` with a warning on the console (T-1096).
static void dz_pages_give_back(uint8_t* p, size_t size) {
#if defined(__EMSCRIPTEN__)
    (void)p;
    (void)size;
#elif defined(__APPLE__)
    if (madvise(p, size, MADV_FREE_REUSABLE) != 0) { madvise(p, size, MADV_DONTNEED); }
#else
    madvise(p, size, MADV_DONTNEED);
#endif
}
void dz_native_pages_reuse(uint8_t* p, size_t size) {
#if defined(__APPLE__)
    // The kernel widens the range to whole pages, and a page that is not reusable is left as
    // it is, so the range need not be aligned. A failure costs only the accounting.
    madvise(p, size, MADV_FREE_REUSE);
#else
    (void)p;
    (void)size;
#endif
}
bool dz_native_pages_commit(uint8_t* p, size_t size) {
    dz_native_pages_reuse(p, size);
    return true;
}
// Small pages for `p[0..size]`, not yet touched: where transparent huge pages are on for every
// mapping, the first touch would take 2 MiB. The pool asks it for the start of its stack and
// of each slot (`SCOPE_SMALL_PAGES`, T-0476, T-0551, T-0556). macOS has none.
void dz_native_pages_small(uint8_t* p, size_t size) {
#ifdef MADV_NOHUGEPAGE
    madvise(p, size, MADV_NOHUGEPAGE);
#else
    (void)p;
    (void)size;
#endif
}
static void dz_pages_unmap(uint8_t* p, size_t size) {
    munmap(p, size);
}
static pthread_mutex_t dz_pages_lock = PTHREAD_MUTEX_INITIALIZER;
static void dz_pages_acquire(void) { pthread_mutex_lock(&dz_pages_lock); }
static void dz_pages_release_lock(void) { pthread_mutex_unlock(&dz_pages_lock); }
// Given back, the range stays reserved. Its callers give back whole multiples of 64 KiB,
// aligned to it from the reservation's start, which is a multiple of every page size.
void dz_native_pages_decommit(uint8_t* p, size_t size) {
    dz_pages_give_back(p, size);
}
// Only the whole pages inside the range: the caller rounds to 4 KiB, and where pages are
// bigger (16 KiB on Apple silicon, 16 or 64 KiB on some ARM Linux) the kernel would widen the
// range out to whole pages (Linux refuses an unaligned start but rounds the end out), and
// give back live memory on either side of the hole.
void dz_native_pages_discard(uint8_t* p, size_t size) {
    const uintptr_t page = (uintptr_t)sysconf(_SC_PAGESIZE);
    const uintptr_t from = ((uintptr_t)p + page - 1) / page * page;
    const uintptr_t to = ((uintptr_t)p + size) / page * page;
    if (to > from) { dz_pages_give_back((uint8_t*)from, (size_t)(to - from)); }
}
size_t dz_native_pages_granularity(void) {
    return (size_t)sysconf(_SC_PAGESIZE);
}
#endif

// A reservation given back stays reserved for the next one of its size, a few at most
// (D-0156): a thread's region stack and slots are reserved as it opens its
// first region and released as it ends, and a program that starts a short thread after
// another (a job each) paid a reservation and its release for every one, 24 µs a thread
// on Linux, twice what the thread itself costs. Whoever releases one has given back the
// pages it used first (`pages_decommit`), all but a few it may keep for the next to use
// without faulting: giving back a whole range costs more than reserving one.
#define DZ_PAGES_CACHED 4
static uint8_t* dz_pages_cache[DZ_PAGES_CACHED];
static size_t dz_pages_cache_size[DZ_PAGES_CACHED];
static size_t dz_pages_cache_len;

uint8_t* dz_native_pages_reserve(size_t size) {
    uint8_t* p = NULL;
    dz_pages_acquire();
    for (size_t i = 0; i < dz_pages_cache_len; ++i) {
        if (dz_pages_cache_size[i] == size) {
            p = dz_pages_cache[i];
            --dz_pages_cache_len;
            dz_pages_cache[i] = dz_pages_cache[dz_pages_cache_len];
            dz_pages_cache_size[i] = dz_pages_cache_size[dz_pages_cache_len];
            break;
        }
    }
    dz_pages_release_lock();
    return p != NULL ? p : dz_pages_map(size);
}

void dz_native_pages_release(uint8_t* p, size_t size) {
    bool kept = false;
    dz_pages_acquire();
    if (dz_pages_cache_len < DZ_PAGES_CACHED) {
        dz_pages_cache[dz_pages_cache_len] = p;
        dz_pages_cache_size[dz_pages_cache_len] = size;
        ++dz_pages_cache_len;
        kept = true;
    }
    dz_pages_release_lock();
    if (!kept) { dz_pages_unmap(p, size); }
}

// `Atomic<T>`'s operations, each on `width` bytes given by address, so one function serves
// every type an `Atomic` holds (spec §22.4). C11's generic functions, which TCC, GCC and
// Clang all have; sequentially consistent, as the C++ shim's are.
#define DZ_ATOMIC_BY_WIDTH(width, OP)          \
    switch (width) {                           \
        case 1: OP(uint8_t); break;            \
        case 2: OP(uint16_t); break;           \
        case 4: OP(uint32_t); break;           \
        case 8: OP(uint64_t); break;           \
        default: abort();                      \
    }

void dz_native_atomic_load(const uint8_t* target, uint8_t* out, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T v = atomic_load((_Atomic T*)(uintptr_t)target);         \
        memcpy(out, &v, sizeof v);                                \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}

void dz_native_atomic_store(uint8_t* target, const uint8_t* value, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T v;                                                      \
        memcpy(&v, value, sizeof v);                              \
        atomic_store((_Atomic T*)target, v);                      \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}

void dz_native_atomic_swap(uint8_t* target, const uint8_t* value, uint8_t* out, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T v;                                                      \
        memcpy(&v, value, sizeof v);                              \
        T old = atomic_exchange((_Atomic T*)target, v);           \
        memcpy(out, &old, sizeof old);                            \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}

void dz_native_atomic_compare_exchange(uint8_t* target, const uint8_t* expected,
                                       const uint8_t* value, uint8_t* out, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T e, v;                                                   \
        memcpy(&e, expected, sizeof e);                           \
        memcpy(&v, value, sizeof v);                              \
        atomic_compare_exchange_strong((_Atomic T*)target, &e, v);\
        memcpy(out, &e, sizeof e);                                \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}

void dz_native_atomic_add(uint8_t* target, const uint8_t* value, uint8_t* out, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T v;                                                      \
        memcpy(&v, value, sizeof v);                              \
        T old = atomic_fetch_add((_Atomic T*)target, v);          \
        memcpy(out, &old, sizeof old);                            \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}

void dz_native_atomic_sub(uint8_t* target, const uint8_t* value, uint8_t* out, size_t width) {
#define DZ_OP(T)                                                  \
    {                                                             \
        T v;                                                      \
        memcpy(&v, value, sizeof v);                              \
        T old = atomic_fetch_sub((_Atomic T*)target, v);          \
        memcpy(out, &old, sizeof old);                            \
    }
    DZ_ATOMIC_BY_WIDTH(width, DZ_OP)
#undef DZ_OP
}
#undef DZ_ATOMIC_BY_WIDTH
