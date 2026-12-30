#include "params.h"

int count_args(int argc, char *argv[]) { return argv == 0 ? -argc : argc; }
int first_of(const char *const names[], const int counts[]) { return names == 0 ? counts[1] : names[0][0]; }
size_t add_up(size_t sizes[], const signed char bytes[]) {
    sizes[1] = 9;
    return sizes[0] + (size_t)bytes[0];
}
int with_callback(char *argv[], int (*call)(void)) { return argv == 0 ? call() : 0; }
void fill(float m[][4]) { m[1][2] = 7.0f; }
