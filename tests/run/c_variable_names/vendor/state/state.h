#pragma once
#ifdef __cplusplus
extern "C" {
#endif

// A struct and a variable of one name, which C keeps apart, and a variable with a field's name.
struct conf { int level; };
extern struct conf conf;
extern int level;
extern int lives;
extern int t_1;

typedef struct Area { int level; int lives; } Area;
Area area_now(void);

// A variable reached through a macro, as a loader of OpenGL's names its functions.
typedef int (*AddProc)(int, int);
extern AddProc state_add;
#define stateAdd state_add

#ifdef __cplusplus
}
#endif
