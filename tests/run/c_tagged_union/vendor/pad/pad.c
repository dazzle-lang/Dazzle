#include "pad.h"

#include <string.h>

static PadEvent queue[16];
static int count = 0;
static int next = 0;

static PadEvent *slot(uint32_t type) {
    PadEvent *e = &queue[count++];
    memset(e, 0, sizeof *e);
    e->type = type;
    return e;
}

void pad_push_key(int32_t code, bool down) {
    PadEvent *e = slot(down ? PAD_EVENT_KEY_DOWN : PAD_EVENT_KEY_UP);
    e->key.code = code;
    e->key.down = down;
}

void pad_push_motion(float x, float y) {
    PadEvent *e = slot(PAD_EVENT_MOTION);
    e->motion.x = x;
    e->motion.y = y;
}

void pad_push_user(uint32_t extra) { slot(PAD_EVENT_USER + extra); }

bool pad_poll(PadEvent *event) {
    if (next == count) {
        return false;
    }
    *event = queue[next++];
    return true;
}

PadEvent pad_key(int32_t code, bool down) {
    PadEvent e;
    memset(&e, 0, sizeof e);
    e.key.type = down ? PAD_EVENT_KEY_DOWN : PAD_EVENT_KEY_UP;
    e.key.code = code;
    e.key.down = down;
    return e;
}

int32_t pad_code(const PadEvent *event) { return event->key.code; }

PadValue pad_value(int32_t id, ValueKind kind, double from) {
    PadValue v;
    memset(&v, 0, sizeof v);
    v.id = id;
    v.kind = kind;
    if (kind == VALUE_WHOLE) {
        v.whole = (int64_t)from;
    } else if (kind == VALUE_REAL) {
        v.real = from;
    } else if (kind == VALUE_FLAG) {
        v.flag = from != 0;
    }
    return v;
}

double pad_value_number(PadValue value) {
    switch (value.kind) {
    case VALUE_WHOLE: return (double)value.whole;
    case VALUE_REAL: return value.real;
    case VALUE_FLAG: return value.flag ? 1 : 0;
    default: return -1;
    }
}

float pad_area(const PadShape *shape) {
    return shape->tag == SHAPE_CIRCLE ? 3 * shape->u.circle.r * shape->u.circle.r
                                      : shape->u.box.w * shape->u.box.h;
}
