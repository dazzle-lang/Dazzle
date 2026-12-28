#include "log.h"

#include <cstdio>

// Made before `main` and destroyed after it, as a library's own log is.
struct Log {
    int lines = 0;
    ~Log() { std::printf("the log closes after %d lines\n", lines); }
};

static Log the_log;

void log_line(int number) {
    the_log.lines++;
    std::printf("line %d\n", number);
    std::fflush(stdout);
}
