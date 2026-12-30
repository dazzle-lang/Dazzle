#pragma once
#include <stdbool.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef bool (*ring_begin)(void** state);
typedef bool (*ring_key)(void* state, int key);
typedef bool (*ring_step)(void* state);
typedef void (*ring_end)(void* state, bool well);

// Calls `begin`, then a key and a step again and again until one says no, then `end`; `most` steps at
// most, where it is not 0. Gives back what the program is to end with.
int ring_enter(int most, ring_begin begin, ring_key key, ring_step step, ring_end end);

#ifdef __cplusplus
}
#endif
