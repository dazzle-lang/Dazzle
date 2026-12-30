#pragma once
extern int device_level;
typedef int (*device_call)(int);
void device_open(device_call each);
int device_opened(void);
int device_step(int n);
/* Which the first version of the program does not call. */
int device_later(int n);
