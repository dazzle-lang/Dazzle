---
id: T-1644
title: A struct with a field built on the main thread only is refused, though every field is given
milestone: M19
status: done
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

**Done in r566.** Two things came with it. A constructor may be the one that leaves the field out, and whether it does goes by what its first
statements assign, which was decided in two places; it is in one now. And `renderer = Renderer(3)` as the first statement built the default
renderer too wherever a `List` or a `String` came after it in the struct; it does not any more.

| Where the code is | |
|---|---|
| A literal, a `let`, a static, a `clone` | `crates/dz_check/src/check/main_thread.rs`, `note_default_ctors`, `note_field_defaults`; `aggregates.rs`, `field_values` |
| A constructor, and a generic's instance | `crates/dz_mono/src/main_thread.rs`, `constructors`, `through_unwritten` |
| Which fields a constructor builds itself | `crates/dz_flow/src/opening.rs` |
