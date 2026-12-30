#include "ring.h"

int ring_enter(int most, ring_begin begin, ring_key key, ring_step step, ring_end end) {
    void* state = 0;
    const bool well = begin(&state);
    int n = 0;
    while (well && (most == 0 || n < most)) {
        n++;
        if (!key(state, 'a' + n % 26) || !step(state)) { break; }
    }
    end(state, well);
    return well ? 0 : 3;
}
