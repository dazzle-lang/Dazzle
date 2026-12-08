#include "memory.h"

/* C, not C++ (D-0145): what the system says the process holds, as
   `tests/run/foreign_thread_regions/native/threads.c` reads it. */

#ifdef _WIN32
#include <windows.h>
#include <psapi.h>

int reserved_mib(void) {
    MEMORYSTATUSEX s;
    s.dwLength = sizeof s;
    if (!GlobalMemoryStatusEx(&s)) { return -1; }
    return (int)((s.ullTotalVirtual - s.ullAvailVirtual) >> 20);
}

/* The commit charge: a decommit (`VirtualFree`) lowers it. */
int committed_mib(void) {
    PROCESS_MEMORY_COUNTERS c;
    if (!GetProcessMemoryInfo(GetCurrentProcess(), &c, sizeof c)) { return -1; }
    return (int)(c.PagefileUsage >> 20);
}

/* The working set: a discard (`DiscardVirtualMemory`) lowers it and leaves the commit. */
int resident_mib(void) {
    PROCESS_MEMORY_COUNTERS c;
    if (!GetProcessMemoryInfo(GetCurrentProcess(), &c, sizeof c)) { return -1; }
    return (int)(c.WorkingSetSize >> 20);
}

int shows_pages_given_back(void) { return 1; }
#elif defined(__APPLE__)
#include <mach/mach.h>

int reserved_mib(void) {
    struct mach_task_basic_info info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    if (task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count) !=
        KERN_SUCCESS) {
        return -1;
    }
    return (int)(info.virtual_size >> 20);
}

/* The physical footprint, what Activity Monitor shows as a process's memory and what the
   system holds it to. The runtime gives pages back with `madvise(MADV_FREE_REUSABLE)`
   (T-0482), which lowers it at once; the pages may stay resident until the system wants the
   memory, so `resident_size` need not move. */
static int footprint_mib(void) {
    task_vm_info_data_t info;
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS ||
        count < TASK_VM_INFO_REV1_COUNT) {
        return -1;
    }
    return (int)(info.phys_footprint >> 20);
}

int committed_mib(void) { return footprint_mib(); }
int resident_mib(void) { return footprint_mib(); }

int shows_pages_given_back(void) { return 1; }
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

/* Linux commits a page as it is first touched, so what is committed is what is resident. */
int reserved_mib(void) { return status_mib("VmSize"); }
int committed_mib(void) { return status_mib("VmRSS"); }
int resident_mib(void) { return status_mib("VmRSS"); }

/* Under ThreadSanitizer or AddressSanitizer, the shadow memory kept for every page the
   program touched stays resident after the page is given back, so that is not seen either.
   Asked of the program as it runs, since the sanitizer's flags (`DZ_CFLAGS`) build the
   program's C but not this library: its runtime is linked in or it is not. */
extern void __tsan_init(void) __attribute__((weak));
extern void __asan_init(void) __attribute__((weak));

int shows_pages_given_back(void) { return __tsan_init == 0 && __asan_init == 0; }
#endif
