---
id: T-0184
title: Emit only the standard library declarations a program reaches
milestone: M15
status: done
done: 63277d1, 2026-12-05
kind: feature
area: tooling
where: `crates/dz_c` (which of `std`'s functions `std.c` defines: today every one, called or not)
---

**Closed 2026-12-05: the cost it was for is gone with the C++ output (T-0342).** It was
written against the C++ output, where every generated file parsed all of `std.h` (about
0.9 MB with `std.cpp`), and trimming that header was the point. The C output has no such
header: a module's `.c` includes only the runtime's `dz_rt.h` (about 14 KB) and declares the
`std` functions it calls itself, and `std.c` and `std.inst.c` (about 430 KB and 135 KB) are
the same text for every program, so they are compiled once per user and shared between
projects (T-0350, `crates/dz/src/shared.rs`). Trimming `std.c` to one program would undo that
sharing for no parse it saves. If an executable's size ever matters, the linker's
`--gc-sections` is the place, not the emitter; that would be a new task.

**What it was.** Every program got all of `std` in C++, whatever it used. Option 3 of
T-0102. It cut against [T-0182](T-0182-one-compiled-standard-library-shared-by.md), a `std`
compiled once and shared, and was to be done only if a precompiled header
([T-0181](T-0181-precompiled-header-for-runtime-standard-library.md)) and a shared `std`
left the targets of [T-0180](T-0180-0-2-build-time-targets-measured.md) unmet. They were met
without it (2026-11-09).
