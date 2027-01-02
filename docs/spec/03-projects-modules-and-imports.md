# 3. Projects, modules, and imports

**A module is a project, and a project is a module.** A project is declared by a
`dazzle.toml` at its root, which names the module and lists the files that belong to it.
Folders only organise files: the compiler never infers anything from the directory layout.

This is the C# and CMake model, not Odin's or Go's, where a folder is a package.

## 3.1 The project file

A project's `dazzle.toml` says what the module is, what it depends on, and how it is built.

```toml
[module]
name    = "engine"
version = "0.4.0"
dazzle  = "0.5"                # the oldest Dazzle it is for; ">=0.5, <0.7" is a range

# Globs, relative to this file. Their order does not matter: the compiler
# reads every declaration of the module before it checks any of them.
sources = ["src/**/*.dz"]
exclude = ["src/platform/ps5/**"]

[dependencies]                     # what every file of this module can name (§3.2)
std   = { open = true }                                  # String, Vec2: written bare
math  = { path = "../libs/math" }                        # math::pow
audio = { path = "../libs/audio", flags = ["NO_MP3"] }   # and turns on its flag NO_MP3 (§12.10)
rl    = { cpp = "raylib" }                               # a C library's headers (§15.1)

[names]                            # a bare name two opened dependencies both export (§3.2)
Vec2 = "std"

[flags]                            # this package's own build flags, read by `#if` (§12.10)
PROFILE = { default = false, doc = "time every frame" }
EDITOR  = false

[build]
cc            = "clang"        # the C compiler (§16.5); `cxx` names the C++ one
cpp_standard  = "c++17"        # what C++ sources and wrappers are compiled against
output        = "static-lib"   # "executable" | "static-lib" | "shared-lib", a library C links (§15.5)
init          = "MyLib_Init"   # a library's setup and its end, the names C calls (§15.5)
shutdown      = "MyLib_Shutdown"
optimize      = "debug"        # "debug" | "release" | "shipping"
type_info     = "used"         # "none" | "used" | "all" (§13)
track_memory  = false          # the allocators' tracking (§14.2); the root's counts
check_trusted = false          # tests check std's trusted clauses (§14.2); the root's counts
check_overflow = false         # true: a release build stops at a sum that does not fit, as a debug one does (§5.1); the root's is for the whole program, a dependency's for its own code
regions       = true           # false: every value on the heap (§14.6); the root's counts
target        = "web"          # what it is built for unless the command says (§12.10); the root's counts
files         = ["assets"]     # files and folders that go with the program, read at the same paths (§16.5); the root's counts

[build.target.web]                 # what changes for a web build (§16.5)
asyncify      = false          # the program hands the browser its frame; true by default; the root's counts

[build.target.windows]             # what changes on Windows (§16.5)
console       = false          # a window and no console beside it; true by default; the root's counts

[fmt]                              # how `dz fmt` lays this project out (§17.3)
max_width    = 100                 # where lists, literals and arrays break: 40 to 400
compact_arms = true                # `case 0 { Kind::Rat }` on one line when it fits

[cpp.libs.raylib]                  # a C library, fetched and built from source (§15.1)
git          = "https://github.com/raysan5/raylib"
version      = "6.0"
root         = "src"
sources      = ["*.c"]
include_dirs = ["."]
import       = ["raylib.h"]        # the headers Dazzle code sees of it
```

"The root's counts" marks a setting read only from the root project's manifest, the one
`dz` was given: it applies to the whole program, so a dependency's value is ignored.

A table or key that is not one of these, or of §15.1's for `[cpp]`, is an error, and so is one
written twice.

A workspace is a root project that depends on sibling projects, by convention in `libs/`:

```
game/
  dazzle.toml            module "game", executable
  src/
    main.dz
    gameplay/            <- just a folder. No meaning to the compiler.
      player.dz
      enemy.dz
    render/
      sprite_batch.dz
  libs/
    engine/dazzle.toml   module "engine"
    math/dazzle.toml     module "math"
```

Every file in `game/src/**` is part of module `game`. It sees every other file's
module-visible declarations without importing anything. Moving `player.dz` from
`gameplay/` to `entities/` changes nothing anywhere, which is the point.

**A program is its events**, written in the root project's module: `on start` makes what the program
keeps, its **state**, and `on tick` is lent it, again and again, until it says to stop. (D-0282)

```dz
struct Shop {
    pub orders: List<String> = List<String>()
}

on start() -> Shop {
    println!("open")
    return Shop{}
}

on tick(shop: &mut Shop) -> Flow {
    shop.orders.push(String("tea"))
    println!("{} orders", shop.orders.len())
    if shop.orders.len() == 3 {
        return .Stop
    }
    return .Continue
}

impl Drop for Shop {
    fn drop(&mut self) {
        println!("closed")
    }
}
```

- **`on start`** runs once, when the statics are built. What it gives back is the state, of any type that
  holds no reference; it may give nothing. It takes no arguments: what the program was started with is
  `Process::args()` (§14.4). With no `on tick` beside it the program ends when it returns, as a tool does.
- **`on tick`** takes the state as `&mut`, or nothing where there is none, and gives back a `Flow`: `.Continue`
  or `.Stop`. It says nothing in a `kills` clause of what it ends in the state, which nothing else looks at.
- **The end** is the state's drop, then the statics'. There is no event for it: `impl Drop` is it (§6.1).
- **An `on start` that can fail** is written `on start() !-> Shop`, or `!-> void`. A failure prints its error and
  where it was made to standard error, and the program's exit code is 1; one that ends any other way gives 0,
  and `Process::exit(code)` ends it with another code. `on tick` cannot fail: it handles the error. A number
  `on start` gives back is the state and no exit code, and with no `on tick` to use it is a warning (`DZ0941`).

No code calls an event, so it is never `pub`, and each has one handler. `on` is a name everywhere else. An event
by another name or of another form is an error (`DZ0938`). A library
that C uses may have an `on start` that gives nothing and cannot fail, which its init runs (§15.5), and no
`on tick`. `fn main`, where a program started until r538, is an error (`DZ0939`), and `dz fix` rewrites it.

**A library declares events of its own**, and a program may be on those instead: it handles them by the library's
name, the one that makes its state among them, and has no `on start` and no `on tick`. The library says when each
happens, and never knows what the state is: it calls it `T`. (D-0282)

```dz
// The library `win`.
pub struct Event {
    pub key: i32
}

pub events<T> {
    /// The window is open: make what the program keeps.
    init() !-> T
    /// A key was pressed.
    input(state: &mut T, ev: &Event) {}
    /// It is time to draw.
    frame(state: &mut T) -> Flow
}

on start<T>() !-> T {
    return init<T>()
}

on tick<T>(state: &mut T) -> Flow {
    let ev = Event{ key: 32 }
    input(state, &ev)
    return frame(state)
}
```

```dz
// A program that uses it.
struct Game {
    pub jumps: i32 = 0
}

on win::init() !-> Game {
    return Game{}
}

on win::input(game: &mut Game, ev: &win::Event) {
    if ev.key == 32 {
        game.jumps += 1
    }
}

on win::frame(game: &mut Game) -> Flow {
    println!("{} jumps", game.jumps)
    return .Stop
}
```

```text output
1 jumps
```

- **A program is written in one of the two ways, never in both.** `on start` or `on tick` beside a handler of a
  library's is an error, and so is a handler of a second library's (`DZ0938`). A program that uses two libraries with
  events handles one's, and calls the functions of the other; or it handles neither's, and calls both from its own
  `on start` and `on tick`, in the order it wants.
- **`pub events<T> { … }`**, one block to a library, lists them. One of them makes the state and gives it back,
  `init() !-> T` or `init() -> T`, and may take what the library has for it. Each of the others is lent the state first, as `&mut T` or `&T`, and
  may take and give back anything a function may, a failure too (`!->`). One with a body, `{}` or what it does
  by itself, may be left out by the program; one without must be handled. An `#if` may stand around some.
- **The library calls an event by its own name**, `frame(state)`, and `init<T>()`. Only what it runs a program with can,
  and a function that says its `T` is such a state, `fn poll<T: events>(state: &mut T)`.
- **`on start<T>() !-> T` and `on tick<T>(state: &mut T) -> Flow`** in the library are those of every program on its events.
- **`on run<T>() -> i32`** takes the place of `on tick<T>` in a library whose events something else calls: one in C, with a
  loop and callbacks of its own, as a phone or a browser has. It is called once, hands over functions that lend the state to the events, and
  gives back the program's exit code. In them `Program`, of `std`, is the program: `Program::start()` makes the state, by `on start`,
  `Program::state()` is where it is, `Program::goes_on()` is asked before each step, and is where new code goes in under `dz dev`
  (§17.6), and `Program::end()` drops it. They are the library's to call in the right order, in `unsafe`.
- **A library built on another** handles that one's events for any state, `on win::frame<T>(state: &mut T) -> Flow`,
  and has its own, one that makes the state among them. A program on its events is run by what the first brings, with nothing said
  of the first, unless the second has an `on tick<T>` of its own, which calls `win::tick(state)` where it wants. `events<T: Named>` asks more
  of the state, a trait the program implements for it (§8.1).
- **An event lent `&mut T` may do anything to the state**, so no reference into it lives across one (§6.7), and it runs on the
  main thread (§22.5).
- **An event lent `&T` may run on any thread, and on many at once**: a server's `request(state: &T, req: &Request) -> Response`. The block
  then says `pub events<T: Share>`, since a state that two threads may not read at once cannot be lent so (§22.2): `T: events`,
  `on start<T>` and `on tick<T>` ask it too, with nothing written. The program's handler takes `app: &App`, needs nothing of the main thread
  (`DZ0595`), and changes only what is in a `Mutex` or an atomic (§22.10). A program whose state is not `Share` is told the field that is not
  (`DZ0531`). While threads are lent the state the library calls none of the others, which would change it under them. (T-1662)
- **`Program::should_return()`** is for a step that lasts, as a server's does: any thread may ask it, and it is `true` once `dz dev` has new
  code or a stop, which waits until the library's `on tick`, or what its `on run` handed over, has returned, all its threads with it. It is
  always `false` in a program that `dz run` or `dz build` makes.

```dz
on tick<T>(app: &mut T) -> Flow {
    let app: &T = app
    parallel for _ in 0..THREADS {
        while !Program::should_return() {
            answer_one(app)         // calls the event `request(app, &req)`
        }
    }
    return .Continue
}
```

- **A handler that ends what a static holds says so**, `-> Flow kills NAMES`, as a function does (§6.7). A library cannot know what its
  handlers end, so it keeps no reference into any static over an event: what a step uses is taken out first,
  `let mut server = take(&mut SERVER) or return .Stop`, and put back after it. What calls events is called, and never kept as
  a value (`DZ0938`), but in `unsafe`, where the code that hands it over answers for that.

A handler of an event the library does not have, a second one, or one of another form is `DZ0938` too.

**`dazzle` says which versions of Dazzle a module is for**, and one read by another is an error
(`DZ0011`), before anything else is said of the program. `"0.5"` is 0.5.0 or
any newer one, 0.5.1 and 0.6 included, as `">=0.5"` is; `"<0.7"` is any older than 0.7; and the two
together, with a comma between, are a range. Each module's own line counts, a dependency's too, and
one without it is for any version. `dz new` and `dz bind` write the current version without its patch
number: write `"0.5.1"` only for a module that uses what 0.5.1 added. An end belongs there once a
version is known to break the module, since one guessed at refuses a Dazzle it may work with. (D-0195)

A module written for an older release than this one, 0.5 read by 0.6, says so once above its errors
when it has any (`DZ0012`): what it needs may only be its newer version. One that builds says
nothing. (D-0196)

**What is new in `std` gives way in such a module.** A release gives `std` new names and its types new methods, and a library that
had one already goes on meaning its own: in a module for 0.6, `Rng` is the one of a library it opened, and `deque.truncate(1)` the
method a library's trait gives a `Deque`, though `std` has both since 0.7. In a module for 0.7 the first is ambiguous (`DZ0310`) and the
second is `std`'s. Where no other has the name, it is `std`'s in every module.

**What a release refuses or removes** is still taken in such a module, or `dz fix` rewrites it there, as the change's row in §21 says,
so the line is kept as it is until the module is brought up to date. Code found to be unsafe is refused whatever the line says.

**Code that means something else in this Dazzle** is a warning in such a module (`DZ0013`), where it is written, or keeps its old
meaning there, as the row says.

**A program has one module of each name** (`DZ0010`), whichever of its modules depends on it.
Two libraries that each bring a different `util` cannot be in one program until one is renamed,
and neither can two versions of one library: every module must depend on the same one. (D-0188)

**One file needs no project**: `dz run lone.dz` and `dz check lone.dz` take a source file that no
`dazzle.toml` in its folder or above lists in its `sources`. It is a project of that one file,
named after it, that depends on nothing but `std`, opened. What the build writes is in the user's
cache folder and never beside the file. A file that a project does list is refused with the
project's folder, which is what to give; and every other command takes a project's folder.
(D-0234)

## 3.2 Imports

**What a module can name is declared once, in its `dazzle.toml`, and holds in every one of
its files.** There is no `import` line to repeat at the top of each file, and one file
cannot call a library `rl` while the next calls it `raylib`. (D-0057)

```toml
[dependencies]
std    = { open = true }                        # String, List, Vec2 — and std::Vec2
engine = { path = "libs/engine", open = true }  # Transform, Mesh — and engine::Transform
rl     = { path = "libs/myraylib" }             # rl::draw_line
GL     = { cpp = "opengl" }                     # GL::DrawArrays
GLES   = { cpp = "gles" }                       # GLES::DrawArrays
```

A dependency names exactly one source: `path` for a project on disk, `git` for one fetched
(below), `cpp` for a `[cpp.libs]` recipe's headers (§15.1), or `via` for a public dependency
of a dependency (below). It may add `open`, `pub`, `export` and `flags`, and a `cpp` one
`namespaces`.

- **The key is the name.** Every file of the module reaches a dependency's exports through
  it: `rl::draw_line`, `GL::DrawArrays`. Renaming a library, or swapping one for another, is
  one line. The key is written in code, so it is an identifier.
- **`open = true` also puts its exports at the root**, so they are written bare. The key
  still works beside them. A game opens what it uses on every line, such as the standard
  library and its engine, and keeps a C API or two platform backends behind a name.
- **`std` is a dependency like any other** (§14.4). It needs no `path`, but it must be
  listed. A module that does not list it cannot name `String` or `Vec2` at all, and one that
  lists it without `open` writes `std::String`. The language's own constructs (`for`, `or`,
  operators, `println!`) work either way, because they reach the standard library without
  naming it. `dz new` writes `std = { open = true }`.
- **Only a dependency's `pub` declarations are reachable**, and never what *it* depends on,
  unless it makes that public (below).
- **`namespaces = ["ImGui"]` on a `cpp` dependency names a namespace of its header bare.**
  `imgui = { cpp = "imgui", namespaces = ["ImGui"] }` makes `ImGui::Begin` mean
  `imgui::ImGui::Begin` in every file of the module. The key still reaches the header's
  global declarations, `imgui::ImGui_ImplSDL3_Init`. The name must not already be used in
  the module (`DZ0318`, §15.2). (D-0109)
- **`export = ["Color", "DrawText"]` exports part of a dependency**, which stays private
  otherwise (below).

### Finding a bare name

A bare name is looked up in this order, and the first place that has it wins:

1. locals and generic parameters;
2. the module's own declarations, in any of its files;
3. a `{ … }` import in this file (below);
4. the module's `[names]` choices, and the C++ namespaces its dependencies name bare with
   `namespaces`;
5. the opened dependencies.

At step 5, **two different declarations of the name are an error** (`DZ0310`), reported on
the line that writes it, not at the manifest. Dependencies have no precedence, by order or
otherwise. With two opened dependencies exporting `Vec2`, `let a = Vec2{}` does not compile
until it is written `std::Vec2`, or the module chooses one:

```toml
[names]
Vec2 = "std"      # a bare `Vec2` is std's, in every file of this module
```

Why: reordering a manifest or upgrading a library must never silently change which
declaration a name means. A dependency that adds a name the module already declares changes
nothing, since the module's own declarations come first. One that adds a name another opened
dependency exports breaks only the lines that write that name bare. Two names for one
declaration, such as a C `typedef`, are not a conflict. (D-0057)

**A dependency nothing in the module names is a warning** on its manifest line (`DZ0313`).
Naming it means a path through its key, an import, an opened name, a `[names]` choice, or a
`via`. A public dependency is part of the module's interface whether or not the module uses
it, so it is never reported.

### Dependencies fetched with git

A module that is not in the repository is named by its repository, and pinned to a release
or a commit:

```toml
[dependencies]
ui    = { git = "https://github.com/someone/dazzle-ui", version = "0.4.0" }  # the tag v0.4.0, or 0.4.0
noise = { git = "https://github.com/someone/noise", rev = "6e9f4c…" }        # a commit, all 40 digits
```

- **One of `version` and `rev` is required** (`DZ0003`). A `version` is a release, the
  repository's tag `v0.4.0` or `0.4.0`. A `rev` is a commit, written in full. A branch is
  neither, since it names different code from one day to the next. `version` and `rev` on a
  dependency that is not `git` are an error (`DZ0004`).
- **`dazzle.lock`, beside the root manifest and checked in, records the commit** each one
  resolved to. It is named after the manifest, so a folder with `one.toml` and `two.toml`, two
  programs of one folder, has `one.lock` and `two.lock`; one that has no lockfile yet starts from what
  the folder's `dazzle.lock` records (D-0211). So every machine builds the same code, and a tag moved upstream changes
  nothing until its entry is deleted. The commit is git's hash of the whole tree, so it is
  also the content's hash. `dz` rewrites the lockfile when a source is new or no longer
  used, and says so. An entry it cannot read, or a `rev`'s that names another commit, is an
  error (`DZ0004`), and the file is left as it is. The lockfiles of dependencies are not read.
- **The `dz` commands fetch** what the project does not have yet, by running `git`, into its
  own `build/deps/`, a folder for each: `build/deps/SDL-5d249570393f/`, the repository and the
  start of its commit. `dz fetch` does only that, and builds the C and C++ libraries (§15.1),
  so the slow part of a first build can be done ahead of it. A source that cannot be fetched
  is `DZ0007`. The editor never fetches: there, a source not there yet is `DZ0008`.
- **What is fetched is read-only**, since nothing notices an edit in it: a source is known by
  its commit. To change a library, keep a copy of your own and name it by `path`. No project
  shares its copy with another, so deleting a project deletes all it fetched, and deleting
  `build/` has the next build fetch it again. The project's own `sources` never match a file
  in `build/deps/`.
- **Fetched source is source.** The repository's `dazzle.toml`, at its root, is read like
  any dependency's, and its own dependencies are resolved from it. Its `sources`, the paths of
  its dependencies and recipes, and the files it names in `#load` stay inside the repository: one
  that leads out, as written or through a symbolic link, is an error (`DZ0004`, and `DZ0919` for
  `#load`), since a fetched module is its commit and nothing else. Nothing in it is run,
  except a `[cpp.libs]` recipe with a CMake build, which is built as one in the repository
  is (§15.1). (D-0110)

### Public dependencies

A dependency is private by default: the module can use it, and modules that depend on *this*
one cannot see it. `pub = true` makes it part of the module's interface:

```toml
# libs/myraylib/dazzle.toml
[dependencies]
std    = { open = true }
native = { cpp = "raylib" }                 # private: only this module writes native::
shapes = { path = "../shapes", pub = true } # public: dependents reach it as rl::shapes
```

A public dependency stays under its own name, one level inside the module that exports it:
`rl::shapes::Rectangle` in a module that calls `myraylib` `rl`. It does not merge into the
exporting module's names, because a wrapper usually reuses the names of what it wraps, and
merging would collide them. A dependent may give it a key of its own, and open it, like any
dependency:

```toml
rlshapes = { via = "rl::shapes", open = true }
```

A `via` path starts at one of the module's own dependency keys, and each later step must be a
public dependency (`DZ0303` otherwise). That key is also how `[names]` chooses one of its
names. A `[names]` value is always a key of `[dependencies]`, never a path: `Rectangle =
"rlshapes"`, not `Rectangle = "rl::shapes"`.

**A private dependency cannot appear in a library's `pub` signature** (`DZ0311`): a `pub`
function's parameters and result, a `pub` struct's `pub` fields and methods, a `pub`
constant's or static's type. `pub fn bounds() -> native::Rectangle` in `myraylib` would hand
its users a value whose type they cannot write. The fix is to export the type (below), to
mark `native` `pub`, or to return a type of the module's own. An executable has no
dependents, so the rule does not apply to one. (D-0058)

### Exporting part of a dependency

**`export` on a dependency names declarations of it that the module exports**, while the
dependency itself stays private. A dependent reaches each under the exporting module's name,
as if the module declared it there:

```toml
# libs/myraylib/dazzle.toml
[dependencies]
native = { cpp = "raylib", export = ["Color", "Rectangle", "DrawText"] }
```

A program depending on `myraylib` as `rl` writes `rl::Color`, `rl::Rectangle{ … }` and
`rl::DrawText(…)`, and cannot write `rl::native` or any other name of raylib's. That is what
a wrapper wants: the library's types in its interface and its own functions in front of the
library's (§15.2).

- **An entry is a `pub` declaration of the dependency**: a type, a function, a constant or a
  static, by its name there. One it does not have is an error on the entry (`DZ0301`).
- **A declaration inside a C++ namespace is exported by its path**, `export =
  ["JPH::EMotionType"]`, and a dependent reaches it by the same path under the module's name,
  `jolt::JPH::EMotionType`. The module's `JPH` holds what was exported through it and nothing
  else of the library's namespace, so `jolt::JPH::BodyID` is not found unless it is listed
  too; it is one of the module's names, as any export is, written `JPH::EMotionType` in the
  module's own files.
- **An exported name is one of the module's names**, so it is also seen bare in the module's
  own files. One the module declares itself, or that two dependencies export, is an error on
  the entry (`DZ0302`).
- **An exported declaration is still its dependency's.** It is the same type, not a copy, so
  `rl::Color` and the dependency's `Color` are one type, and a `pub` signature may use it
  (no `DZ0311`).
- **Exports are exported again** like the module's own declarations: a module depending on
  `myraylib` may export `Color` from it in turn. `open`, `[names]` and `via` treat them as
  the module's own names. (D-0174)

### `import` in a file

**`import` is the exception**, for when one file wants something the manifest does not give
it. It has two forms, each visible only in the file that writes it:

```dz
import phys::{ Vec3, Body }     // a bare Vec3 is phys's in this file, even if std opens one
import engine::render as gfx    // a shorter name for a path, in this file
```

The path starts at a name the module already has: a dependency key, or a public dependency
inside one (`rl::shapes`). An import cannot reach a module the manifest does not list
(`DZ0303`). Any other form, such as a bare `import phys`, is `DZ0312`, since the manifest
already declares what it would. (D-0057)

### `::` everywhere, and what a module's name is

**`::` is the only scope separator, everywhere.** A dependency, a public dependency inside
it, an enum member and an associated function all use it, so `rl::shapes::Rectangle::new`
reads from the outside in, and no level needs a different separator.

A module's `name` in `[module]` identifies the project, in error messages and in the
generated C. It is an identifier, or several joined by `::` (`"engine::render"`); `std` and
the names under it are the standard library's. Code never writes the name: it writes the key
a dependent chose.

### Cycles

Circular dependencies between modules are an error (`DZ0006`). Circular references *within*
a module are fine: declaration order never matters inside a module.

## 3.3 `::` versus `.`

`::` is the compile-time operator: its left side is always a name known at compile time, a
module, a type, an enum or a union. `.` is the run-time operator: its left side is always a
value.

```dz
math::PI                        // module member
Sprites::Selected               // enum member
Textures::Missing               // associated constant of a type
T::is_trivially_copyable        // compile-time type query
Buffer<f32>::with_capacity(8)   // associated function of an instantiation

buf.length()                    // method on a value
p.field                         // auto-derefs through ^ and & as deep as needed
```

There is no `->`: `.` dereferences pointers automatically.

**There is no turbofish.** Generic arguments are written the same way in expressions as in
types: `Buffer<f32>::with_capacity(8)`, not `Buffer::<f32>::…`. Rust needs the extra `::`
because `a < b > (c)` is a valid expression there. In Dazzle comparison is
**non-associative** (§11.1), so that is already a syntax error and the ambiguity does not
exist.

The same holds for a method's own type arguments after `.`: `list.map<f32>(to_float)`
(§8.1). They are taken as type arguments only when a call follows the `>`, so `n.len < max`
is still a comparison.

The one remaining case is an argument list: `f(a<b, c>(d))` could be two comparisons or one
generic call. The parser takes the **generic reading**, and the comparisons are written
`f((a < b), (c > (d)))`.
