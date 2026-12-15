---
id: T-0678
title: A pointer from C handed to a function that kills through it is refused (DZ0436)
milestone: M12
status: done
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

## What was decided

The user's call, 2026-12-15: **the call stays refused, and a library with handles gets a
binding.** Accepting it was tried first and undone. A C pointer was taken as C's own
memory when nothing the C call was given could point into Dazzle's, so a kill through it
ended nothing. That made `kills h` say nothing to a caller: `h` stayed usable after a
call that claims to kill it, and a wrapper `close(h)` over a `frees` function let `main`
use `h` after it was freed. Making the recipe say what each C function does to a pointer
was weighed next, and dropped: each library has its own rules for its handles, and the
project file would end up listing much of SDL's API.

So a handle lives in a struct that owns it, an `own ^T` field freed in its `drop`, with the
C calls in its methods: a binding, written once in Dazzle. The binding's one `unsafe` is
where it takes ownership of the pointer C made. The program passes the struct by `&mut`
and needs no clause. That already checked clean; what was missing was a help that says
so, and the pattern written down.

## Done

2026-12-15.

- **The help.** A call refused because a raw pointer it kills through points at memory the
  check cannot see is now `DZ0436` "a raw pointer is passed to a function that kills
  through it". Its own help says to keep the handle in a struct that owns it and call C
  from its methods (spec §15.2), or to use `unsafe`. Every other `DZ0436` keeps its help.
  A raw pointer read out of a field gets the same message, which fits it as well: the
  check cannot see what any raw pointer points at.
- **The pattern.** Spec §15.2 has a new part, "A binding for a library with handles", with
  SDL's window as its example. The paragraph before it no longer says a wrapping module is
  only for what a header cannot say. The site's C interop page has the same section. No
  §21 row: this documents the language as it was.
- **The test.** `a_c_handle_passed_on_is_told_to_live_in_a_binding` in `crates/dz/tests/run.rs`
  checks this task's program and the binding written for it. The program is the one
  error, `DZ0436` at the call, with the new help. The binding checks clean. It is in
  `run.rs`, not `tests/flow/`, since a flow file cannot name a C library.

The user's SDL2 + ImGui program needs rewriting with a `Window` and a `Context` struct, as
in §15.2.

## Where the code is

| What | Where |
|---|---|
| where `DZ0436` "a call effect has unknown provenance" is raised: a mutable parameter whose argument has no origin and is not a temporary | `crates/dz_flow/src/ties/body.rs`, the call's `effects` loop (`unbound_are_temporaries`, around line 3180) |
| how an argument's origins become the clause's bindings | same function, `origins` and `params` just above |
| a C call's own kills (`kills_unknown`, `self.foreign`), which `main` passes through | same function, where `self.foreign` takes `signature.sig.kills_unknown` |
| the rule: a call with no clause to read kills through its `&mut` and `^mut` arguments | spec §6.7, "A call with no clause to read" |
| what holds every body to its clause, and made this reachable | T-0567 |
| the reason this case gets, `RAW_POINTER_KILLED`, and where it is chosen (`raw`) | `crates/dz_flow/src/ties/body.rs`, the call's `effects` loop |
| the help each reason gets | `crates/dz_flow/src/ties/report.rs`, the `unfollowed` loop |
| the pattern | spec §15.2, "A binding for a library with handles"; the site's `tour/cpp-interop.md` |
