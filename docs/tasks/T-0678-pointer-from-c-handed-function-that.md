---
id: T-0678
title: A pointer from C handed to a function that kills through it is refused (DZ0436)
milestone: M12
status: open
kind: bug
area: ownership
---

Valid code refused. A pointer that came from C, passed to a Dazzle function that hands it
on to C, cannot be written in safe code at all: without a clause the function is `DZ0415`,
and with the clause the call is `DZ0436`. Nothing in the program can be a view into what
the pointer points at, so the call is safe, and the only ways out are `unsafe` or moving the
C call into the caller. Found 2026-12-15 in a user's SDL2 + ImGui program after T-0567
(2026-12-12) began holding every body to its clause: its `start_panel(window, context)`
passed the GL context from `SDL_GL_CreateContext` on to `ImGui_ImplSDL2_InitForOpenGL`, and
compiled before T-0567.

## The program

A C library of three functions, `keeps = []` and `thread_safe = true` in its recipe:

```c
void *make_handle(void);
void use_handle(void *h);
void free_handle(void *h);
```

```dz
fn start(h: ^mut void) kills h {
    lib::use_handle(h)
}

fn main() {
    let h = lib::make_handle()
    start(h)                    // error[DZ0436]: a call effect has unknown provenance
    lib::free_handle(h)
    println!("done")
}
```

- Without `kills h`, `start` is `DZ0415`: a C call has no clause to read, so it kills
  everything reachable through its `^mut` arguments (spec §6.7), and the body must say so.
- With it, `start(h)` is `DZ0436`. `h` is a C call's result, so it has neither places nor
  views, and is not a temporary either, so the clause's `h` binds to nothing and the effect
  is marked incomplete.
- `lib::use_handle(h)` written in `main` itself is accepted: a kill through a local whose
  provenance is C's is followed there.

## What it should do

Accept the call. A kill of what a pointer from C points at ends no view this body holds,
since no Dazzle view can be into memory only C has handed out; it is what the direct C call
in `main` already concludes. The fix is to bind such an argument to a place that stands for
"C's memory", or to treat it as `temporary` does, rather than to leave the parameter
unbound. Hold it to the same answer as the direct call: a pointer from C that was earlier
converted from a Dazzle `^mut T` still has that `T`'s provenance.

Tests: the program above in `tests/flow/` (accepted, no `// expect:`), and its `kills h`
removed as a `DZ0415` case beside it.

## Where the code is

| What | Where |
|---|---|
| where `DZ0436` "a call effect has unknown provenance" is raised: a mutable parameter whose argument has no origin and is not a temporary | `crates/dz_flow/src/ties/body.rs`, the call's `effects` loop (`unbound_are_temporaries`, around line 3180) |
| how an argument's origins become the clause's bindings | same function, `origins` and `params` just above |
| a C call's own kills (`kills_unknown`, `self.foreign`), which `main` passes through | same function, where `self.foreign` takes `signature.sig.kills_unknown` |
| the rule: a call with no clause to read kills through its `&mut` and `^mut` arguments | spec §6.7, "A call with no clause to read" |
| what holds every body to its clause, and made this reachable | T-0567 |
