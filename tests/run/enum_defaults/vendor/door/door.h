#ifndef DOOR_H
#define DOOR_H

/* No enumerator is 0, and C zeroes a `DoorDesc` all the same. */
typedef enum DoorSide { DOOR_LEFT = 1, DOOR_RIGHT = 2 } DoorSide;

typedef struct DoorDesc {
    DoorSide side;
    int      width;
} DoorDesc;

#endif
