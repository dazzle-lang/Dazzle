<!--
Asked to write a program in Dazzle? Read docs/agents/write-a-program.md.
Working on the compiler? CLAUDE.md applies, not that guide.
(A comment, so that the rendered page opens with the language; the same pointer is under
"Quick start", where a reader of the rendered page finds it.)
-->

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/logo-dark.svg">
    <img src=".github/logo-light.svg" alt="Dazzle" width="420">
  </picture>
</p>

<p align="center">
  <strong>Memory-safe systems programming without a garbage collector or Rust-style borrowing restrictions.</strong>
</p>

<p align="center">
  <a href="https://dazzle-lang.github.io/playground/?example=order-reference">Try Dazzle in your browser</a> ·
  <a href="https://dazzle-lang.github.io/tour/overview/">Take the tour</a> ·
  <a href="#quick-start">Get started</a> ·
  <a href="https://dazzle-lang.github.io/spec/">Language specification</a>
</p>

Dazzle is a light, safe systems programming language for games, engines, and native
software. It checks references for invalidation, chooses where memory is allocated, and
calls C libraries straight from their headers, without writing bindings.

## Why Dazzle?

- **Safe references, without a borrow checker.** Dazzle checks which operations
  can invalidate a reference, instead of forbidding otherwise-safe aliasing.
- **Memory placement without allocator plumbing.** No garbage collector and no
  allocator arguments in ordinary code. The compiler chooses where allocations
  live; scope and ownership determine when memory is released.
- **Builds that keep up with you.** A one-function edit of a game is built again in about a
  quarter of a second. While you work, `dz` makes the machine code itself, with Cranelift, and
  runs no C compiler on your program; for release it writes C, which clang, GCC or MSVC
  optimises. Cranelift is new since 0.6, whose builds all go through C.
- **New code in a running program.** `dz dev` puts what you changed into a game as it runs,
  with its state, its window and its sounds where they were. New since 0.6.
- **Direct C interoperability.** Use C libraries from their headers, built from
  source by `dz`, without writing a wrapper layer.
- **Safe threads, checked at compile time.** `parallel for` and `parallel` blocks
  run on every core, and the compiler refuses any pass that writes what another touches.

## Change the code while it runs

`dz dev --watch` puts each save into the running program. The window stays open and the ball keeps
moving, and the count of its bounces, shown by the last edit, goes back to the start of the program.

<p align="center">
  <img src=".github/hot-reload.gif" alt="VS Code beside a window with a bouncing ball. Four edits to the program, on start and on tick in one file, each saved, change the text, the background, the ball and a new line of text in the open window, each in about half a second." width="100%">
</p>

## Watch where memory goes

One program, built twice. With regions, the compiler puts each string in the
memory of the list it joins: one chunk per function, filled by bumping a
pointer and reclaimed in one step when the function returns.

<p align="center">
  <img src=".github/regions.gif" alt="The program runs line by line. main's and show_preview's strings and lists fill one chunk per function, and each function's return reclaims its chunk at once: 2 mallocs in the whole run." width="100%">
</p>

Built heap only (`DZ_REGIONS=0`), the same run is a `malloc` for every string
and array, and a `free` for each one.

<p align="center">
  <img src=".github/heap-only.gif" alt="The same program built heap only: each string and array is a malloc of its own, freed one by one: 8 mallocs, 2 reallocs and 8 frees." width="100%">
</p>

[Step through it yourself](https://dazzle-lang.github.io/tour/memory-placement/#watch-it-run)

## See Dazzle in action

Dazzle's examples use native graphics, physics, and audio libraries.

<p align="center">
  <a href="examples/sdl3"><img src="examples/sdl3/screenshot.avif" alt="3D SDL3 scene with a Dear ImGui control panel" width="49%"></a>
  <a href="examples/stb"><img src="examples/stb/screenshot.png" alt="CPU-rendered ray-traced scene" width="49%"></a>
</p>
<p align="center">
  <a href="examples/sdl3">3D scene · SDL3 + Dear ImGui</a> &nbsp; · &nbsp;
  <a href="examples/stb">Ray tracer · stb</a>
</p>
<p align="center">
  <a href="examples/box2d"><img src="examples/box2d/screenshot.gif" alt="Box2D rigid-body physics simulation" width="49%"></a>
  <a href="examples/sokol"><img src="examples/sokol/screenshot.gif" alt="Particle fountain rendered with sokol" width="49%"></a>
</p>
<p align="center">
  <a href="examples/box2d">Physics · Box2D + sokol</a> &nbsp; · &nbsp;
  <a href="examples/sokol">Particle fountain · sokol</a>
</p>

There's also a [Breakout game](examples/breakout),
[a real-time audio synthesizer](examples/miniaudio), and
[a minimal raylib window](examples/raylib).

## Safe references without giving up useful aliasing

> The code here is for the Dazzle being built, 0.7. In 0.6, the release, a program starts at `fn main()`
> where it says `on start()`, and there is no `on tick`: the loop is written in `main`.

```rust
struct Order {
    pub number: i32
    pub total_cents: i32
}

on start() {
    let mut orders = List<Order>()
    orders.push(Order{ number: 17, total_cents: 2000 })

    let number = &orders[0].number
    orders[0].total_cents += 500
    println!("Order {}: {} cents", number, orders[0].total_cents)

    orders.push(Order{ number: 18, total_cents: 1200 })
}
```

The reference to `number` stays valid when you update `total_cents`.
If you move the last `push` **before** `println!`, it can relocate the list's
storage and invalidate the reference. Dazzle rejects the later use and points
to the operation responsible—not just the place where the reference is read.

[Try both versions in the browser](https://dazzle-lang.github.io/#safe-code-without-a-borrow-checker)
· [Learn the reference rules](https://dazzle-lang.github.io/tour/safety/)

## Let the compiler place memory

```rust
fn add_notice(messages: &mut List<String>) kills messages@items {
    messages.push(String("Your order is ready for pickup."))
}

on start() {
    let mut notices = List<String>()
    add_notice(&mut notices)
    println!("{}", notices[0])
}
```

Nothing in `add_notice` says where the new string's memory comes from. In Rust
or C++ it would be a heap allocation, freed string by string; in Zig or Odin
you would pass an allocator. In Dazzle the compiler decides: the string goes
into the same memory as the list it's pushed into, here `on start`'s scope, and is
released with it in one step when `on start` ends. Call `add_notice` with a list
from another scope, and the string follows that scope. When the compiler can't
prove that's safe, it uses the heap. `dz placements` shows each decision.

[Follow allocations across two calls](https://dazzle-lang.github.io/tour/memory-placement/)

## Errors are values, and absence is too

```rust
fn half(n: i32) !-> i32 {
    if n % 2 != 0 {
        return error("{} is odd", n)
    }
    return n / 2
}

fn quarter(n: i32) !-> i32 {
    let h = half(n) or return           // pass the failure on
    return half(h) or return
}

on start() {
    let a = quarter(8) or 0
    let b = quarter(6) or { e ->
        println!("failed: {}", e.message)
        -1
    }
    println!("{} {}", a, b)
}
```

A function that can fail says so with `!->`. There are no exceptions and no `Result` to
unwrap: every call to it is followed by `or`, which supplies a value, runs a block, returns,
or panics. The same `or` handles a `T?` that may be `none`.

## Tagged unions and exhaustive `switch`

```rust
union Shape {
    Circle { r: f32 }
    Rect { w: f32, h: f32 }
    Empty {}
}

fn area(s: &Shape) -> f32 {
    switch s {
        case Circle(&c) { return 3.14 * c.r * c.r }
        case Rect(&r) { return r.w * r.h }
        case Empty { return 0.0 }
    }
}
```

`switch` never falls through, is a value when you want one, and is refused if a variant is
left out, so adding a variant shows you every place that has to handle it.

## Threads the compiler checks

```rust
fn total(xs: &List<i32>, out: &mut i32) {
    for &x in xs {
        out += x
    }
}

on start() {
    let mut xs = List<i32>()
    for i in 0..1000 {
        xs.push(i)
    }
    parallel for &mut x in xs {
        x += 1
    }
    let mut a = 0
    let mut b = 0
    parallel {
        total(&xs, &mut a)       // both only read `xs`, and each writes its own result
        total(&xs, &mut b)
    }
    println!("{} {}", a, b)
}
```

`parallel for` runs a loop's passes on a pool of workers, and `parallel { … }` runs calls
side by side. With `into all`, each thread gathers in an `all` of its own, and they are merged when the
loop ends. The same analysis that checks references refuses a pass that writes what
another reads, at compile time. `spawn`, `Mutex<T>` and `Atomic<T>` are there for the rest.

## Use C libraries directly

This is Dazzle calling **raylib's C API**. `on start` makes what the program keeps, and `on tick`
draws one frame, again and again, until it gives `.Stop`. Since no loop holds the program, `dz dev`
can put new code in between two frames:

```rust
struct Game {
    pub x: i32
}

on start() -> Game {
    rl::InitWindow(800, 450, "Dazzle + raylib")
    rl::SetTargetFPS(60)
    return Game{ x: 190 }
}

on tick(game: &mut Game) -> Flow {
    if rl::WindowShouldClose() {
        return .Stop
    }
    if rl::IsKeyDown(rl::KEY_RIGHT) {
        game.x += 4
    }
    rl::BeginDrawing()
    rl::ClearBackground(rl::RAYWHITE)
    rl::DrawText("Hello from Dazzle", game.x, 200, 40, rl::DARKGRAY)
    rl::EndDrawing()
    return .Continue
}

impl Drop for Game {
    #[main_thread]
    fn drop(&mut self) {
        rl::CloseWindow()
    }
}
```

A `dazzle.toml` manifest names the library's source, fetched with git and pinned
in `dazzle.lock`, and the headers to import. `dz` builds it from its sources, or with
the library's own CMake where it has one, as SDL does, and exposes its API as a Dazzle module: functions, structs, enums, constants and
macros. SDL, RGFW, sokol, stb, miniaudio and Box2D are all used this way in the
examples. raylib is used through its binding, [`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib),
a module of Dazzle in its own repository that `dz bind` first wrote from the header, which makes
the window a value, `rl::Window::open(…)`, draws in the frame it begins, `d.draw_text`,
and gives an image, a font or a sound a type that frees it.

C++ headers are imported too (classes, overloads and named template instances),
which the [SDL3 example](examples/sdl3) uses to call Dear ImGui. The C output
reaches them through `extern "C"` wrappers `dz` writes and compiles once.

[See how C interop works](https://dazzle-lang.github.io/tour/cpp-interop/)

## Quick start

**Linux / macOS**

```sh
curl -fsSL https://dazzle-lang.github.io/install.sh | sh
```

**Windows (PowerShell)**

```powershell
irm https://dazzle-lang.github.io/install.ps1 | iex
```

**Create and run a project**

```sh
dz new hello
cd hello
dz run
```

On Linux and Windows, a release carries TCC, which builds a debug build with no compiler of
your own (Linux needs the C library's headers, `libc6-dev` or your system's equivalent). An
optimised build uses clang, GCC or MSVC, and macOS builds with Xcode's command line tools. No
installation is needed to try the [browser playground](https://dazzle-lang.github.io/playground/).
For platform requirements, release builds, and source installation, see the
[installation guide](https://dazzle-lang.github.io/start/install/).

**Asked to write a program in Dazzle, or handing that to a coding agent?** Start from
[docs/agents/write-a-program.md](docs/agents/write-a-program.md): getting `dz`, making a
project, and looking things up offline. Work on the compiler follows [CLAUDE.md](CLAUDE.md)
instead, not that guide.

## More of the language

- **Ownership and deterministic destruction.** Values move by default;
  `clone` makes copies and `drop` releases owned resources.
- **Invalidation in the signature.** A function that may invalidate references
  says what with a `kills` clause, checked against its body, so a caller knows
  without reading it, and `dz fix` writes the clause for you.
- **No heap where you say so.** `#[no_heap]` on a function makes the compiler
  prove that it, and everything it calls, allocates nothing on the heap: a
  frame's update loop, an audio callback.
- **Enforced encapsulation.** Everything is private by default; `protected`,
  `pub(module)` and `pub` widen it, and the compiler holds every access to them.
- **Types and metaprogramming.** Generics checked where they are defined, so an
  error points at your code and never at an instantiation; traits, type packs,
  hygienic declarative macros, and reflection through one `Type`.
- **Memory you can audit.** `dz placements` shows where each allocation goes,
  the editor shows it on hover, and a build with memory tracking reports every
  leak, double free and `Rc` cycle by the line that made it.
- **Modules and dependencies.** Project manifests define modules and library
  imports; Git dependencies can be pinned in `dazzle.lock`.
- **Compiler and editor tools.** `dz fmt`, `dz test`, `dz check`, `dz explain`,
  `dz fix`, and a language server with a [VS Code extension](https://marketplace.visualstudio.com/items?itemName=dazzle-lang.dazzle-lang): hover, go to definition,
  implementations, call hierarchy, and what each body kills.
- **Built to work with coding agents.** `dz doc` reads the specification offline,
  `dz api` prints signatures, `dz query` follows a name to its uses, `dz rename`
  renames it, every diagnostic comes as JSON, and `dz new --agent` writes a project
  an agent can start from.

[Walk through the language](https://dazzle-lang.github.io/tour/overview/)
· [Explore tooling](https://dazzle-lang.github.io/tour/tooling/)

## Benchmarks and project status

Dazzle publishes [nine end-to-end benchmarks](https://dazzle-lang.github.io/project/benchmarks/)
against C++ and Rust, with methodology and results. They are useful measurements of
those programs—not a blanket performance guarantee.

**Dazzle 0.6 was released on December 27, 2026.** It compiles to C, built by clang, GCC,
MSVC or the TCC it ships with, on Linux, macOS, and Windows, and to the web through
Emscripten: `dz build --target web` makes a page of a game from the source that runs on the
desktop. The C++ backend is gone ([why](#why-dazzle-left-c-behind)). The language is young
and continues to change. The standard library is growing, and parts of the editor tooling
are unfinished. Dazzle has safe multithreading checked at compile time, on the desktop and
the web: `parallel for` loops, `parallel` blocks and their results, threads, a mutex,
atomics, `Once` and channels, and closures. Freestanding embedded targets are not
implemented yet. References are checked twice, by two checkers written apart. `dz dev` puts new code in a running
program, and Cranelift makes debug builds.

Safe Dazzle code has **no undefined behavior, on one thread or many**: no use of
freed memory and no data races, checked at compile time. That is the rule the compiler is
held to, and it is not there yet: programs written to break it still find some that are
accepted and should not be. Each is treated as the worst kind of bug, and fixed first. Please
[report one](https://github.com/dazzle-lang/Dazzle/issues) if you meet it. `unsafe` blocks and
the C libraries you call carry their own safety obligations.

[Current status](https://dazzle-lang.github.io/project/status/)
· [Release notes](docs/releases/v0.6.0.md)
· [The roadmap](docs/roadmap.md)
· [Roadmap and backlog](docs/tasks.md)

## Why Dazzle left C++ behind

Up to 0.3, Dazzle compiled to C++17 and imported C++ headers. From 0.4 it no longer uses
C++ as a backend, and has two instead:

- **C**, built by whichever C compiler you have: clang, GCC, MSVC or TCC. An optimising
  compiler makes the release build. It runs on any platform with a C compiler;
- **Cranelift**, generating code inside `dz` itself, which makes the builds you work with
  (new since 0.6).

Its foreign interface is **C's**. C++ headers are still imported, and the C reaches them
through `extern "C"` wrappers `dz` generates.

Dazzle started with a clear goal: a high-level language that compiled to C++, so that it
could work with C++ directly and use its enormous ecosystem of libraries, classes and
templates. The promise was that you could bring Dazzle into any C++ project (a game engine,
a microcontroller firmware, a game, a desktop application) and use large C++ libraries
directly, with no wrappers and no bindings.

That worked well until I started using Dazzle on a real project: a large program where you
iterate all day: run it, make a change, run it again, make another change. The build times
were insane. Generating C++ files and then waiting for Clang to compile them is a long
process, and that is simply not how I want the language to feel.

And there was a deeper problem. Working with C++ libraries directly means Dazzle code
living under C++'s rules, and on that boundary Dazzle loses what makes it worth using:
**ties and automatic memory placement**. It would lose its safety, and its biggest
strength along with it.

So I had to decide what Dazzle is: a language that is light and safe, or a heavier one that
you can use to work inside C++ projects directly.

I chose the first. I think Dazzle has much more to offer without the tie to C++. Most
libraries already have C APIs, and Dazzle keeps its easy interoperability: you still name a
header in your manifest and call the library, with nothing to write in between.

The numbers that settled it, from a one-function edit of a 4,000-line game
([D-0145](docs/decisions/D-0145-c-is-the-foreign-interface-and.md)):

| Build | Rebuild after the edit | Peak memory |
|---|---|---|
| 0.3's C++ backend, through clang++ | 883 ms | 162 MB |
| The C backend, through clang | 511 ms | 124 MB |
| The C backend, through TCC | 263 ms | 103 MB |

Through TCC, compiling the edited module takes 14 ms instead of 607 ms; most of what is left
is Dazzle's own front end, which is where the next gains are.

Leaving C++ also frees the backend. Dazzle lowers a program to one plain form (drops written
out, temporaries named, every type concrete) before any code is written, so C is one way to
emit it and **Cranelift** is another: those are Dazzle's two backends. Cranelift runs
inside `dz`, with no C written and no C compiler started; it makes debug builds that run
faster than unoptimised C; and what it makes can be swapped into a game while it keeps
running. The C backend stays for
optimised release builds and for every platform Cranelift does not target: consoles, 32-bit
microcontrollers, the web.

**Dazzle is still experimental, and says so.** Each release tries new ideas, some of them
run into problems, and some decisions get revisited, as this one was. That is deliberate:
the language is shaped by writing real programs in it, and 0.x means it is not yet stable.
Every change is recorded in the [changelog](docs/spec/21-changelog.md), and every design
question with its reasoning in the [decisions](docs/decisions/README.md).

## Documentation and contributing

- [First program](https://dazzle-lang.github.io/start/first-program/) — get started with the language and CLI
- [Language tour](https://dazzle-lang.github.io/tour/overview/) — examples of the key features
- [Language specification](docs/spec/README.md) — precise syntax and semantics
- [Design decisions](docs/decisions/README.md) — why the language works this way
- [Contributing](CONTRIBUTING.md) — report issues or work on Dazzle

Dazzle's language design is authored by its maintainer. The compiler, tests,
and much of the documentation have been written with Claude from that design
and specification. [Read about the development process](CLAUDE.md).

Dazzle is available under the [MIT license](LICENSE).
