/* For `RTLD_DEFAULT` on Linux; first, since it counts only before every header. */
#define _GNU_SOURCE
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
#include <string.h>

/* What `GetProcessMemoryInfo` fills, declared here and the function found in kernel32 at
   run time (`K32GetProcessMemoryInfo`, Windows 7 and later), since TCC ships no `psapi.h`
   and the bundled TCC builds every test program (`the_bundled_tcc_builds_every_c_program`). */
typedef struct Counters {
    DWORD cb;
    DWORD PageFaultCount;
    SIZE_T PeakWorkingSetSize;
    SIZE_T WorkingSetSize;
    SIZE_T QuotaPeakPagedPoolUsage;
    SIZE_T QuotaPagedPoolUsage;
    SIZE_T QuotaPeakNonPagedPoolUsage;
    SIZE_T QuotaNonPagedPoolUsage;
    SIZE_T PagefileUsage;
    SIZE_T PeakPagefileUsage;
} Counters;

typedef BOOL(WINAPI* GetCounters)(HANDLE, Counters*, DWORD);

static int process_counters(Counters* c) {
    static GetCounters get = NULL;
    if (get == NULL) {
        HMODULE k = GetModuleHandleA("kernel32.dll");
        if (k == NULL) { return 0; }
        FARPROC f = GetProcAddress(k, "K32GetProcessMemoryInfo");
        if (f == NULL) { return 0; }
        /* Copied, not cast: a cast between function pointer types warns on some compilers. */
        memcpy(&get, &f, sizeof get);
    }
    c->cb = (DWORD)sizeof *c;
    return get(GetCurrentProcess(), c, (DWORD)sizeof *c) ? 1 : 0;
}

int reserved_mib(void) {
    MEMORYSTATUSEX s;
    s.dwLength = sizeof s;
    if (!GlobalMemoryStatusEx(&s)) { return -1; }
    return (int)((s.ullTotalVirtual - s.ullAvailVirtual) >> 20);
}

int committed_mib(void) {
    Counters c;
    if (!process_counters(&c)) { return -1; }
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
   this library: its runtime is linked in or it is not. Looked for by name, not through a
   weak reference, which macOS's linker and the bundled TCC both refuse when nothing defines
   it. */
#ifdef _WIN32
int measures_memory(void) { return 1; }
#else
#include <dlfcn.h>
int measures_memory(void) { return dlsym(RTLD_DEFAULT, "__asan_init") == NULL; }
#endif
