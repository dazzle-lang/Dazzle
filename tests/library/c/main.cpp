// The same header, read by C++ (spec §15.5): it says `extern "C"` itself.
#include "engine.h"

#include <stdio.h>

int main() {
    engine_init();
    engine_World w = engine_world(1.5f, 2.0f);
    printf("%d %.1f %d %d\n", static_cast<int>(engine_step(&w, "ab")), w.at.x,
           static_cast<int>(w.class_), static_cast<int>(engine_world_size() == sizeof w));
    engine_free(w);
    engine_shutdown();
    return 0;
}
