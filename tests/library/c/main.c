/* The C program `crates/dz/tests/library.rs` links with the library beside it, built warning-clean
   as C11. With an argument it misuses the library instead, which a checking build refuses. */
#include "engine.h"

#include <stdio.h>
#include <string.h>

static int32_t twice(int32_t x) { return x * 2; }

static void farewell(int32_t steps) { printf("taken down after %d steps\n", (int)steps); }

static int misuse(const char* how) {
    engine_World w;
    if (strcmp(how, "early") == 0) {
        printf("%d\n", (int)engine_world_size());
    } else if (strcmp(how, "late") == 0) {
        engine_init();
        engine_shutdown();
        w = engine_world(0.0f, 0.0f);
        printf("%d\n", (int)w.kind);
    } else if (strcmp(how, "init-twice") == 0) {
        engine_init();
        engine_init();
    } else if (strcmp(how, "shutdown-first") == 0) {
        engine_shutdown();
    }
    return 0;
}

int main(int argc, char** argv) {
    engine_World w;
    engine_Point p;
    engine_Tank t;
    if (argc > 1) { return misuse(argv[1]); }

    engine_init();
    engine_at_shutdown(farewell);

    w = engine_world(1.5f, 2.0f);
    printf("same size: %d\n", engine_world_size() == sizeof(engine_World));
    printf("kind %d, at %.1f %.1f, class %d\n", (int)(w.kind == engine_Kind_Moving), w.at.x, w.at.y,
           (int)w.class_);
    printf("path %.1f %.1f, grid %d %d\n", w.path[1].x, w.path[2].x, (int)w.grid[0][1],
           (int)w.grid[1][0]);
    printf("limit %d %.1f, near %d %d\n", (int)w.limit.has, w.limit.value, (int)w.near_.v0,
           (int)w.near_.v1);
    printf("goal %d %.1f\n", (int)w.goal.has, w.goal.value.y);
    printf("shape %d %.2f\n", (int)w.shape.tag, w.shape.u.v0.radius);
    printf("layers %d, title %.5s, last %d\n",
           (int)(w.layers == (engine_Layer_Ground | engine_Layer_Air)), (const char*)w.title.ptr,
           (int)w.last);

    printf("step %d\n", (int)engine_step(&w, "ab"));
    printf("step %d\n", (int)engine_step(&w, "abc"));
    printf("drawn %d, labels %d\n", (int)w.drawn, (int)engine_label_bytes(&w));
    engine_free(w);

    p = engine_apply(w.at, engine_Kind_Gone, twice, 'a', true, NULL);
    printf("applied %.1f\n", p.x);
    p = engine_apply(p, engine_Kind_Idle, twice, 0x1F600, false, &p);
    printf("applied %.1f\n", p.x);

    t = engine_tank();
    printf("tank %d %d, power %d\n", (int)t.hp, (int)t.armour, (int)engine_power(&t));

    engine_shutdown();
    return 0;
}
