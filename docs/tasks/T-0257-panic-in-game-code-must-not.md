---
id: T-0257
title: A panic in game code must not take down an editor that runs the game in-process
milestone: M13
status: open
kind: design
area: tooling
where: `crates/dz_c/src/runtime.rs` (`dz_panic`); spec §9.8 (panics abort), §16.5 (no exceptions), §17.6 (hot reload)
---

Raised by the user on 2026-11-18: a game engine written in Dazzle loads the game as a DLL,
and a panic aborts (§9.8), so every bug in game code would take the engine with it. Set
aside for later, with hot reload, since both are about keeping the game running while it is
edited.

**The user's preference: Unity's model**, where the game runs and draws inside the editor's
own process, not Godot's separate game process. So process isolation alone does not answer
it; a panic has to be stopped inside the process.

**What was discussed, 2026-11-18:**

1. **A panic handler** in `std`: code the engine registers that runs before the abort
   (flush the log, autosave, report). M17 already plans one for targets with no stdio.
   Needed under any answer; does not by itself keep the editor alive.
2. **Panics that unwind, in development builds**, as Rust's `panic = "unwind"`: a panic is
   caught by the engine around each system or frame. Safe code has no undefined behaviour
   (§1.1), so after a panic memory is intact and only the game's own data may be
   half-updated, which the engine handles by dropping the frame or restoring a snapshot (the
   type table, §13, already serialises any type). Shipping builds abort.

   **Rewritten 2026-12-05 for the C output.** The 2026-11-18 discussion assumed Dazzle
   compiled to C++, where a panic could throw a C++ exception and every `drop`, being a C++
   destructor, would run on the way out with no new code generation. C has neither (D-0145,
   T-0342): `dz_panic` (`crates/dz_c/src/runtime.rs`) prints and aborts, and a scope's drops
   are calls the C output writes at each exit. So unwinding is now a code-generation choice:
   - **`setjmp`/`longjmp` to the engine's catch**: cheap and portable, every C compiler
     including TCC, but it skips the drops of every frame it leaves. Memory stays safe; what
     those frames owned leaks, and a lock one held stays held.
   - **Cleanups the unwinder runs**: the C output marks each owned local for cleanup and
     builds development code with unwind tables, `__attribute__((cleanup))` with
     `-fexceptions` on clang and GCC, `__try`/`__finally` under MSVC, and the panic raises a
     forced unwind. Every drop runs; nothing for TCC, which would keep aborting.
   - **Returning through every frame**: a panic sets a flag and every call checks it, as a
     `!->` call's failure is checked. Portable and exact, and a branch after every call in a
     development build.

   Costs to decide against, whichever: an unwind must stop before it crosses a C library's
   frame (a raylib callback), or the program is lost anyway; and a worker's panic, which
   D-0096 has abort, would then come back out of the `parallel` block. A design for the
   user, and a §21 row, since what a panic does changes.
3. **What no in-process answer covers**: a segfault in a C library, a stack overflow, a
   driver fault. Unity has the same limit.

**Decided 2026-12-06 (the user):** **stays open** until hot reload is tried.
