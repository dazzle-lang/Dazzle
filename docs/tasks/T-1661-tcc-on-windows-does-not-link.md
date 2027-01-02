---
id: T-1661
title: TCC on Windows does not link InterlockedExchange and InterlockedCompareExchange of windows.h
milestone: none
status: done
kind: bug
area: toolchain
filed: 2027-01-02
---

With the bundled TCC on Windows a C source that calls two of `<windows.h>`'s does not link: `unresolved reference to __atomic_exchange_n`, and `__atomic_compare_exchange_n`. Found by the network package. Clang, GCC and MSVC build it.

```c
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdio.h>
int main(void) {
    LONG a = 0;
    LONG r = InterlockedCompareExchange(&a, 1, 0);
    LONG q = InterlockedExchange(&a, 5);
    printf("%ld %ld %ld\n", r, a, q);
    return 0;
}
```

**Why:** `tools/tcc/_mingw.h` writes `__sync_lock_test_and_set` and `__sync_val_compare_and_swap`, which MinGW's headers make them of, as `__atomic_exchange_n` and `__atomic_compare_exchange_n`. TCC has neither: it knows the two
without `_n`, which take a pointer, and its own `stdatomic.h` makes a `__atomic_compare_exchange_n` of one. `InterlockedExchangeAdd` is a `__atomic_fetch_add`, which it has.

**What is done:** the two are written by `__atomic_exchange` and `__atomic_compare_exchange`, with the values in variables. Tried with TCC and GCC on 32 and 64 bits and on pointers, and with four threads that add up by compare and swap. `tools/release.py` tries both functions, by
Cranelift and through C, in the `windows.h` check it runs on an archive where there is no other C compiler; that check fails with the `lib/tcc` from before. A `lib/tcc` made earlier needs its `include/_mingw.h` replaced by the new one.

| What | Where |
|---|---|
| the two macros | `__sync_lock_test_and_set`, `__sync_val_compare_and_swap` in `tools/tcc/_mingw.h` |
| what makes `lib/tcc`, and tries it | `windows_header` in `tools/release.py` |
