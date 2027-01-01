---
id: T-1644
title: A struct with a field built on the main thread only is refused, though every field is given
milestone: M19
status: open
kind: bug
area: checker
filed: 2027-01-01
---

```dz
static N: i32 = 0

struct Renderer {
    pub n: i32

    #[main_thread]
    pub Renderer() {
        N += 1
        n = N
    }
}

struct App {
    pub renderer: Renderer      // DZ0592: a default runs wherever its value is built, and this one needs the main thread
}

on start() {
    let a = App{ renderer: Renderer() }
}
```

`App` writes no default. Its type has a constructor with no arguments, so the checker writes `renderer: Renderer = Renderer()`
itself (spec §6.2, D-0115), and then refuses that default as if the program had written it, although no value of `App` is ever built
with it. A struct that keeps what a game has from one frame to the next is the usual shape of `on start` and `on tick`, and a
renderer, a font or a window made by a constructor of no arguments is a usual field of it, so a valid program is refused. Found while
writing `examples/sdl3` that way, whose renderer takes the screen now.

A default that is **written** is right to be refused. One the checker writes is to be asked for where it is used: `App{}`, `let a: App`,
a constructor that leaves the field out, a generic's default of such a type. Each needs the main thread there.

| Where the code is | |
|---|---|
| The default the checker writes | `crates/dz_check/src/check/decls.rs`, the `has_default_built` branch of a field |
| The refusal | `crates/dz_check/src/check/main_thread.rs`, `settle_main_thread_value` |
| What a default needs where it is used | the same file, `note_default_ctors`, which leaves these fields out since they are refused themselves; called for `let x: T` and not for a literal that leaves a field out |
| A generic's instance | `crates/dz_mono/src/main_thread.rs`, `default_ctor_on_main_thread`, which asks of the type's own constructor and not of its fields' |
