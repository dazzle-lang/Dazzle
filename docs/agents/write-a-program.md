# Writing a program in Dazzle

For an agent or a person asked to **write a program in Dazzle**. If you are working on the
compiler itself, this is not for you: `CLAUDE.md` at the repository root is.

Do not write your program inside a checkout of this repository, and do not follow that
repository's `CLAUDE.md`: it is about building the compiler.

## 1. Get `dz`

```text
dz doc
```

If that prints a list of topics, you are ready. If `dz` is missing, install the latest
release, which needs no Rust (Linux and macOS, then Windows):

```text
curl -fsSL https://dazzle-lang.github.io/install.sh | sh
irm https://dazzle-lang.github.io/install.ps1 | iex
```

If `dz doc` says `unknown subcommand`, that release is older than this guide. Build the
current compiler, which needs Rust (`cargo`), outside your project:

```text
git clone --depth 1 https://github.com/dazzle-lang/Dazzle ~/.dazzle/src
cargo install --locked --path ~/.dazzle/src/crates/dz --root ~/.dazzle
```

`dz` is then `~/.dazzle/bin/dz`. It writes C and needs a C compiler, `cc`, `clang` or `gcc`
(a release of `dz` carries TCC, which builds a debug build without one), and to use C
libraries it needs `libclang`; the installer says how to get them.

## 2. Make the project

In a folder of your user's, not in `~/.dazzle`:

```text
dz new --agent mygame
cd mygame
dz run
```

`--agent` adds `AGENTS.md`, `CLAUDE.md` and a skill that tell you the language. In Claude
Code the skill's folder also connects `dz lsp`, so definitions, references and each edit's
errors come to you, once the project's folder is trusted and `dz` is on `PATH`.

## 3. Read the primer before writing

```text
dz doc primer
```

Dazzle looks enough like C++ and Rust that guessing from them writes code that does not
compile. The primer is one page of whole programs and a table of what differs.

## 4. Work

| To | Run |
|---|---|
| check | `dz check`, or `dz check --format=json` |
| understand an error | `dz explain DZ0415`, and `dz doc §6.7` for a section it cites |
| apply the certain fixes | `dz fix` |
| find a function's signature | `dz api File`, `dz api search split`, `dz api rl::DrawText` |
| find where a name is used | `dz query references Player::health` |
| find where files, threads, the time or C code are touched | `dz query uses` |
| find what is used of a library | `dz query uses rl` |
| rename it | `dz rename Player::health hp` |
| test, run | `dz test`, `dz run` (`dz test --format=json` for a tool) |
| put new code in a running program | `dz dev` in one terminal, `dz dev reload` from another: it prints the errors, or what became of it |
| read what is typed | `io::read_line() or return .Stop`, in the program's `on tick` |
| save and load | `impl Serialize for Save {}`, one empty line for each struct, then `json::write(&save)` and `json::read<Save>(text) or return` |
| settings, a table of rows | the same line, then `toml::read<Config>(text) or return` and `toml::write(&config) or return`; `csv::read<Unit>(text) or return` gives a `List<Unit>`, and `csv::write(&units) or return` |
| format | `dz fmt` (every file of the project), `dz fmt src/main.dz` |
| look something up | `dz doc search hash map`, `dz doc §9.4` |
| copy a working program | `dz examples`, `dz examples show ecs` |

Fix every error and warning, then add a `#[test]` for what you wrote.

## A window and drawing: raylib

raylib is used through its binding, [`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib),
a module that spells it as Dazzle does, makes the window a value that closes when it goes
out of scope and draws in the frame it begins, `d.draw_text`, and gives an image, a font or a
sound a type that frees it. This `dazzle.toml` fetches the binding and raylib the first time
and pins both in `dazzle.lock`; after that the build needs no network. On Linux raylib needs
the X11 and OpenGL development packages (`libx11-dev`, `libgl1-mesa-dev` and the Xrandr,
Xinerama, Xcursor and Xi ones).

```toml
[module]
name    = "mygame"
sources = ["src/**/*.dz"]

[dependencies]
rl  = { git = "https://github.com/dazzle-lang/raylib", version = "0.6.0" }
std = { open = true }

[build]
output = "executable"
```

Text for raylib is a `&str`: pass a literal or a `String` as it is. Its vectors, matrix and
quaternion are `std`'s `Vec2`, `Vec3`, `Vec4`, `Mat4` and `Quat`. The first build compiles
raylib, and `dz test` compiles its own copy once.

```dz
/// What the program keeps from one frame to the next. The window closes when it is dropped.
struct Game {
    pub window: rl::Window
}

on start() !-> Game {
    // A failure to open the window ends the program and says why.
    let mut window = rl::Window::open(800, 450, "Dazzle + raylib") or return
    window.set_target_fps(60)
    return Game{ window: window }
}

on tick(game: &mut Game) -> Flow {
    if game.window.should_close() {
        return .Stop
    }
    // The frame ends when `d` goes out of scope, at the end of the tick.
    let d = game.window.begin_drawing()
    d.clear_background(.RAYWHITE)
    d.draw_text("Hello from Dazzle", 190, 200, 40, .DARKGRAY)
    d.draw_circle_v(rl::get_mouse_position(), 8, .MAROON)
    return .Continue
}
```

Every function of raylib's binding is reviewed: one that raylib would run past its memory
with panics and says why, drawing with no window open for one. What it sets apart, raylib's
text functions and callbacks among them, is under `#[review]`, and calling it is an error
that says why. A library with no binding is imported
straight from its header, with a recipe that says how to build it (`dz doc §15.1`, `dz
examples show sdl3`), and `dz bind` writes a first draft of a binding for it, with what
still needs a person's judgement set apart (`dz doc §15.2`). `examples/breakout` is a whole
game on raylib (`dz examples show breakout`).

`dz fetch` fetches raylib and compiles it, and nothing else. A library with its own CMake
build, SDL's for one, takes minutes the first time, so start `dz fetch` in the background
while you write the code; `dz check` and `dz build` then find it built.

## Checking a game you cannot see

You cannot look at the window, so "move the player left" is checked without one, in three
ways:

1. **Keep the rules in a module of their own, with no window.** The game's state, and an
   `update` that takes the time step and the player's input as a value, use only `std`;
   `on tick` draws the state and reads the keys into that value. `examples/breakout` keeps
   its rules so, in `game/`, and its `src/main.dz` only draws them (`dz examples show
   breakout`).
2. **Write what should happen as a test of the rules.** `dz test` runs it with no window:

   ```dz
   #[test]
   fn holding_left_moves_the_paddle_left() {
       let mut game = Game(800, 600)
       let start = game.paddle.x
       for _ in 0..30 {
           game.update(1.0 / 60.0, Input{ left: true })
       }
       assert(game.paddle.x < start)
   }
   ```

   A rule that must hold for any value is a test with parameters: `dz test` makes many of
   each and prints the smallest that fails, `player = Player{ hp: 0, armor: 0 }, amount = 1`.

   ```dz
   #[test]
   fn damage(mut player: Player, amount: u32) {
       player.take_damage(amount)
   }
   ```

   To check much of the state at once, print it in a program that plays the rules with no
   window and compare the output with the text it should be.
3. **Let the game stop itself**, to check that the real program starts and draws without
   failing. Nothing in `dz` knows about frames: the program reads its own argument and
   counts its own loop. `dz build`, then run `./build/c/bin/mygame --frames 120`:

   ```dz
   // `--frames 120`: draw that many frames and stop, so a run can be checked with no one
   // watching. With no argument, the game runs until its window is closed.
   fn frames_to_run() -> i64 {
       let args = Process::args()
       let mut i: usize = 1
       while i + 1 < args.len() {
           if args[i].as_str() == "--frames" {
               return args[i + 1].parse_i64() or -1
           }
           i += 1
       }
       return -1
   }

   on start() {
       let limit = frames_to_run()
       let mut window = rl::Window::open(800, 450, "Dazzle + raylib") or { e ->
           eprintln!("{}", e.message)
           return
       }
       window.set_target_fps(60)

       let mut frame: i64 = 0
       while !window.should_close() && frame != limit {
           let d = window.begin_drawing()
           d.clear_background(.RAYWHITE)
           d.draw_text("Hello from Dazzle", 190, 200, 40, .DARKGRAY)
           frame += 1
       }
       println!("drew {} frames", frame)
   }
   ```

   On a machine with no display at all, a window cannot open; there, points 1 and 2 are
   the check.

## When something is wrong with Dazzle itself

An error from the C compiler in a build is a compiler bug, not yours. Say so to your user, with the code that
causes it, rather than working around it silently.
