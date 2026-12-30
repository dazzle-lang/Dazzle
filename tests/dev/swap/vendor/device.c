/* A C library with a state of its own, as a window or an audio device is one: `dz dev` keeps it
   where it is while the code of the program is swapped (T-1580). */
#include "device.h"

int device_level = 1;
static device_call saved;
static int opened, steps;

void device_open(device_call each) {
    saved = each;
    opened++;
}

int device_opened(void) { return opened; }

int device_step(int n) {
    steps++;
    device_level++;
    return saved(n) * 1000 + steps;
}

int device_later(int n) { return n + steps; }
