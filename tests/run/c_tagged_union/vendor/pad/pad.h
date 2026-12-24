#ifndef PAD_H
#define PAD_H

#include <stdbool.h>
#include <stdint.h>

/* SDL's shape: a union whose every member starts with the tag, which is its first member. */
typedef enum PadEventType {
    PAD_EVENT_FIRST = 0,
    PAD_EVENT_KEY_DOWN = 0x300,
    PAD_EVENT_KEY_UP,
    PAD_EVENT_MOTION = 0x400,
    PAD_EVENT_USER = 0x8000
} PadEventType;

typedef struct PadKeyEvent {
    uint32_t type;
    int32_t code;
    bool down;
} PadKeyEvent;

typedef struct PadMotionEvent {
    uint32_t type;
    float x, y;
} PadMotionEvent;

typedef union PadEvent {
    uint32_t type;
    PadKeyEvent key;
    PadMotionEvent motion;
    uint8_t padding[96];
} PadEvent;

void pad_push_key(int32_t code, bool down);
void pad_push_motion(float x, float y);
void pad_push_user(uint32_t extra);
bool pad_poll(PadEvent *event);
PadEvent pad_key(int32_t code, bool down);
int32_t pad_code(const PadEvent *event);

/* A tag beside an anonymous union, whose members C makes the struct's own. */
typedef enum ValueKind { VALUE_NOTHING = 0, VALUE_WHOLE, VALUE_REAL, VALUE_FLAG } ValueKind;

typedef struct PadValue {
    int32_t id;
    ValueKind kind;
    union {
        int64_t whole;
        double real;
        bool flag;
    };
} PadValue;

PadValue pad_value(int32_t id, ValueKind kind, double from);
double pad_value_number(PadValue value);

/* A tag beside a union with a name, numbers alone, and a tag below zero. */
#define SHAPE_CIRCLE (-1)

typedef struct PadShape {
    int32_t tag;
    union {
        struct { float r; } circle;
        struct { float w, h; } box;
    } u;
} PadShape;

float pad_area(const PadShape *shape);

#endif
