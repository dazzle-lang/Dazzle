---
id: T-0385
title: An exception from a destructor terminates instead of panicking
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). The wrappers' prelude has `dzw_guard(function, where, f)`,
which runs `f` in the same `try` every wrapper's call has and makes an exception a
`dz_panic_cpp`. The drop wrapper (`dzw_…_drop_N`), its heap-kept twin's `delete`, the
reset (`dzw_…_reset_N`) and the `dzw_sink` / `dzw_box_sink` destructors of a class passed by
value run in it, naming the destructor as C++ does: ``panic: C++ exception from
`hz::ThrowsInDtor::~ThrowsInDtor`: from a destructor``. A sink has the call's location; a drop
has none, since drop glue takes no location, and `dz_panic_cpp` now leaves the `at` line out
for a null one. Tested by `THROWS_IN_DTOR` in `tests/run/cpphazards`
(`cpp_hazards_panic_where_each_flag_says`); probe f1 panics under clang with ASan and UBSan,
plain clang and gcc.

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
| The drop, reset and default wrappers, and the sinks | `crates/dz_c/src/wrap.rs`, `units` and `Lib::prelude` (`dzw_guard`); `callable` for a call's own `try` |
| The panic, with no location for a drop | `crates/dz_c/src/runtime.rs`, `dz_panic_cpp` |

**Done when** the probe panics with D-0149's message, in `tests/run/cpphazards` behind a flag.
