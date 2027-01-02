#include "state.h"

static int add(int a, int b) { return a + b; }

extern "C" {
struct conf conf = { 3 };
int level = 7;
int lives = 2;
int t_1 = 6;
AddProc state_add = add;
Area area_now(void) { return Area{ level, lives }; }
}
