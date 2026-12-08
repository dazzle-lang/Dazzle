#include "threads.h"

/* C, not C++ (D-0145): the operating system's threads, POSIX's or Windows', and what it
   says the process holds. */

typedef struct Job {
    void (*work)(int);
    int id;
} Job;

static int g_reserved_in_thread = 0;

#ifdef _WIN32
#include <windows.h>
#include <psapi.h>

int reserved_mib(void) {
    MEMORYSTATUSEX s;
    s.dwLength = sizeof s;
    if (!GlobalMemoryStatusEx(&s)) { return -1; }
    return (int)((s.ullTotalVirtual - s.ullAvailVirtual) >> 20);
}

int committed_mib(void) {
    PROCESS_MEMORY_COUNTERS c;
    if (!GetProcessMemoryInfo(GetCurrentProcess(), &c, sizeof c)) { return -1; }
    return (int)(c.PagefileUsage >> 20);
}
#elif defined(__APPLE__)
#include <mach/mach.h>

static int task_mib(int resident) {
    struct mach_task_basic_info info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    if (task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count) !=
        KERN_SUCCESS) {
        return -1;
    }
    return (int)((resident ? info.resident_size : info.virtual_size) >> 20);
}

int reserved_mib(void) { return task_mib(0); }
int committed_mib(void) { return task_mib(1); }
#else
#include <stdio.h>
#include <string.h>

/* A `/proc/self/status` line's kB, as MiB. */
static int status_mib(const char* key) {
    FILE* f = fopen("/proc/self/status", "r");
    char line[256];
    long long kb = -1;
    size_t n = strlen(key);
    if (f == NULL) { return -1; }
    while (fgets(line, sizeof line, f) != NULL) {
        if (strncmp(line, key, n) == 0 && line[n] == ':') {
            if (sscanf(line + n + 1, "%lld", &kb) != 1) { kb = -1; }
            break;
        }
    }
    fclose(f);
    return kb < 0 ? -1 : (int)(kb >> 10);
}

int reserved_mib(void) { return status_mib("VmSize"); }
int committed_mib(void) { return status_mib("VmRSS"); }
#endif

static void run(Job* job) {
    job->work(job->id);
    int now = reserved_mib();
    if (now > g_reserved_in_thread) { g_reserved_in_thread = now; }
}

int reserved_mib_in_thread(void) { return g_reserved_in_thread; }

#ifdef _WIN32
static DWORD WINAPI thread_main(LPVOID p) {
    run((Job*)p);
    return 0;
}

void run_threads(void (*work)(int), int count) {
    for (int i = 0; i < count; ++i) {
        Job job = { work, i };
        HANDLE t = CreateThread(NULL, 0, thread_main, &job, 0, NULL);
        WaitForSingleObject(t, INFINITE);
        CloseHandle(t);
    }
}
#else
#include <pthread.h>

static void* thread_main(void* p) {
    run((Job*)p);
    return NULL;
}

void run_threads(void (*work)(int), int count) {
    for (int i = 0; i < count; ++i) {
        Job job = { work, i };
        pthread_t t;
        pthread_create(&t, NULL, thread_main, &job);
        pthread_join(t, NULL);
    }
}
#endif

/* Whether what the process has committed is what the program holds. Under AddressSanitizer
   it is not: freed blocks wait in its quarantine, and the shadow of every page touched stays,
   so a few hundred threads' worth of lists stay counted after they are given back. Asked as
   the program runs, since the sanitizer's flags (`DZ_CFLAGS`) build the program's C but not
   this library: its runtime is linked in or it is not. */
#ifdef _WIN32
int measures_memory(void) { return 1; }
#else
extern void __asan_init(void) __attribute__((weak));
int measures_memory(void) { return __asan_init == 0; }
#endif
