---
id: T-0385
title: An exception from a destructor terminates instead of panicking
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** D-0149 makes an exception that reaches Dazzle a panic, but the drop
wrapper has no `try`:

```cpp
class ThrowsInDtor { public: explicit ThrowsInDtor(int v); ~ThrowsInDtor() noexcept(false); int v; }; // throws for v < 0
```

```dz
{ let t = hz::ThrowsInDtor(-1) }    // terminate called after throwing std::runtime_error
```

**The fix.** `dzw_…_drop`, and the `dzw_sink` / `dzw_box_sink` destructors, put the
destructor call in the same `try` as every other wrapper and call `dz_panic_cpp` with the
class's name and where the value was dropped.

## Where the code is

| What | Where |
|---|---|
| The drop wrapper | `crates/dz_c/src/wrap.rs`, the drop and sink functions; `callable` for the `try` |

**Done when** the probe panics with D-0149's message, in `tests/run/cpphazards` behind a flag.
