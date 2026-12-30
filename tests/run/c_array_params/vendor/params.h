#pragma once
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

int count_args(int argc, char *argv[]);
int first_of(const char *const names[], const int counts[]);
size_t add_up(size_t sizes[], const signed char bytes[]);
int with_callback(char *argv[], int (*call)(void));
void fill(float m[][4]);

#ifdef __cplusplus
}
#endif
