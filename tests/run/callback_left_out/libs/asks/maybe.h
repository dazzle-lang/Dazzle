typedef int (*asked)(int);

static inline int maybe(asked f, int n) { return f ? f(n) : n; }

static inline int maybe_text(int (*f)(const char *, int), int n) { return f ? f("", n) : n * 2; }
