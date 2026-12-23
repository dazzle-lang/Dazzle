#include "cpu.h"
#if defined(_WIN32)
#include <windows.h>
unsigned cpu_ms(void) {
    FILETIME made, ended, kernel, user;
    if (!GetProcessTimes(GetCurrentProcess(), &made, &ended, &kernel, &user)) { return 0; }
    return (unsigned)((kernel.dwLowDateTime + user.dwLowDateTime) / 10000);
}
#else
#include <time.h>
unsigned cpu_ms(void) { return (unsigned)(clock() / (CLOCKS_PER_SEC / 1000)); }
#endif
