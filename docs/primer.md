# Dazzle primer

Dazzle is a systems language for the places C++ is used. It compiles to C, which any C
compiler builds (clang, GCC, MSVC, or the TCC `dz` ships), with a Cranelift backend planned
beside it; 0.3 compiled to C++17 (D-0145). It calls C libraries from their headers, and C++
ones through C wrappers `dz` generates (D-0146). It is close
enough to C++ and Rust to mislead you, so read "What is not like C++ or Rust" before writing.
Every `dz` block here is a whole program that compiles; a block marked as an error is refused
with the code shown. `dz explain DZ0401` gives any code's rule with a wrong and a right
program.

## Commands

```text
dz new hello          a project: dazzle.toml, src/main.dz, a test
dz run                build and run          dz test       run every #[test]
dz check              errors only, no C      dz check --format=json   for a tool
dz fix                apply the fixes the compiler is sure of (--dry-run to see them)
dz fmt                format                 dz explain DZ0401        a diagnostic
dz api File           signatures and docs    dz api search <words>    find a function
dz query <name>       declared where, what   dz query references <name>
dz query uses         files, threads, C …    dz query uses <library>  what is used of it
dz rename <name> <new>                       rename it everywhere, checked first
dz doc §6.7           the specification      dz doc search <words>    find a section
dz examples           programs to copy
dz build --release    optimised
```

Do not guess what `std` or a library offers: `dz api` prints the signature.

## A project

A project is one module, named by `dazzle.toml`. Its files share one namespace: there are no
imports between them, and folders mean nothing.

```toml
[module]
name    = "hello"
sources = ["src/**/*.dz"]

[dependencies]
std = { open = true }     # `open`: write `List`, not `std::List`

[build]
output = "executable"
```

## The basics

```dz
const LIMIT: i32 = 3

fn add(a: i32, b: i32) -> i32 {
    return a + b                     // a function's result is always `return`ed
}

on start() {
    let x = 2                        // i32
    let mut total: i64 = 0           // `mut` to change it
    for i in 0..LIMIT {
        total += add(i, x) as i64    // no implicit numeric conversions: write `as`
    }
    let mut n = 0
    while n < 3 {
        n += 1
    }
    let parity = if n % 2 == 0 {
        "even"
    } else {
        "odd"
    }
    println!("{} {} {}", total, n, parity)
}
```

Types: `i8` to `i64`, `u8` to `u64`, `isize`, `usize`, `f32`, `f64`, `bool`. A length or an
index is a `usize`. A sum that does not fit its integer type panics
in a debug build and wraps in a `--release` one.

A function's result is never its last line: it is `return`ed. A block used as a value does
give its last expression, as the `if` that makes `parity` does, and an `or { … }` block.

A `!` after a name marks a macro, code written for you where it is called: `println!`,
`print!`, `eprintln!`, `eprint!`, `format!`, `panic!`, and the log's `log_debug!`,
`log_info!`, `log_warn!`, `log_error!`, which `dz run --log debug` picks from. `assert(…)`,
`error(…)` and `sizeof(T)` are the compiler's own functions and take no `!`.

## Structs and methods

Everything is private unless `pub` or `pub(module)`. A method takes `&self` to read or
`&mut self` to change, and names fields bare, but calls the type's other methods on `self`:
`self.hit()`, never a bare `hit()`.

```dz
pub struct Counter {
    pub name: String
    m_hits:   u32 = 0                    // fields have defaults; nothing is uninitialised

    pub Counter(name: &str) {            // a constructor is named after its struct
        self.name = String(name)
    }

    pub fn hit(&mut self) {
        m_hits += 1
    }

    pub fn hits(&self) -> u32 {
        return m_hits
    }
}

struct Point {
    pub x: f32
    pub y: f32
}

on start() {
    let mut c = Counter("door")
    c.hit()
    let p = Point{ x: 1.0, y: 2.0 }      // a literal, for a struct with no constructor
    println!("{} {} {} {}", c.name, c.hits(), p.x, p.y)
}
```

## Values move or copy

Plain data (numbers, `bool`, structs of them) is copied. Anything that owns memory (a
`String`, a `List`, a `Box`) **moves** when used by value. To keep both, `.clone()`.

```dz
fn consume(s: String) {
    println!("{}", s)
}

on start() {
    let a = String("text")
    consume(a.clone())       // a copy
    consume(a)               // `a` is moved here and gone
}
```

```dz error=DZ0401
fn consume(s: String) {
    println!("{}", s)
}

on start() {
    let a = String("text")
    consume(a)
    consume(a)
}
```

## References

`&T` reads and `&mut T` changes. They live only in locals, parameters, results and `view
struct`s — never in an ordinary field. A container given them, `List<&str>`, is a view itself
and lives where they do. There are **no lifetimes** and no
borrow checker: a `&mut` and a `&` to one value may coexist. What is checked is that nothing
is used after it may have been freed or moved.

```dz
fn bump(n: &mut i32) {
    n += 1                         // a reference is used as the value; no `*`
}

fn first(xs: &List<i32>) -> &i32 in xs@items {
    return &xs[0]                  // the result is in `xs`'s elements
}

on start() {
    let mut x = 1
    bump(&mut x)
    let mut xs = List<i32>()
    xs.push(x)
    println!("{}", first(&xs))
}
```

A result that points says where with `in`: `in xs@items` is the list's elements, and
`dz fix` writes the narrowest place the body returns from. `std`'s `pop` says `-> T? in
self@home`: what it takes out was in the list's memory.

## Invalidation: `kills`

A function that may move or free memory its caller can see says so after its signature, in a
`kills` clause: the most it may kill, never less than its body does. A reference into what
was killed cannot be used. `dz fix` writes most clauses for you: the paths that die, or the
whole parameter, `kills world`, once there would be four of them. If a reference of yours
then dies at a call that does not really touch its memory, the error names the narrower
clause to write on the function called.

```dz
fn fill(xs: &mut List<i32>) kills xs@items {     // `push` may reallocate `xs`
    xs.push(1)
}

on start() {
    let mut xs = List<i32>()
    fill(&mut xs)
    println!("{}", xs.len())
}
```

```dz error=DZ0413
on start() {
    let mut xs = List<i32>()
    xs.push(1)
    let first = &xs[0]
    xs.push(2)                       // may move the array `first` points into
    println!("{}", first)
}
```

`@items` names the memory a type owns: `xs@items`, or `self.names@items` for a `pub` field, which
`dz fix` does write. A struct gives the memory its private fields own a
public name with a `tie`, and its methods name that. `dz fix` does not choose names, so a
method that grows its own list needs the `tie` from you:

```dz
struct Log {
    m_lines: List<String>

    tie @lines = m_lines@items      // what callers may hold a view of

    pub Log() {}                    // `m_lines` starts as an empty list

    pub fn add(&mut self, line: &str) kills self@lines {
        m_lines.push(String(line))
    }

    pub fn len(&self) -> usize {
        return m_lines.len()
    }
}

fn record(log: &mut Log) kills log@lines {     // passed on: the caller says it too
    log.add("started")
}

on start() {
    let mut log = Log()
    record(&mut log)
    println!("{}", log.len())
}
```

## Absence: `T?`

There is no null reference. `T?` holds a `T` or `none`. A lookup gives a reference or nothing,
`(&T)?`: `xs.get(i)`, `map.get(&k)`, `xs.first()`, and text that may be absent is `(&str)?`.
`^T` is C's pointer, which only C and `unsafe` code use.

```dz
fn find(xs: &List<i32>, want: i32) -> usize? {
    let mut i: usize = 0
    while i < xs.len() {
        if xs[i] == want {
            return i
        }
        i += 1
    }
    return none
}

on start() {
    let mut xs = List<i32>()
    xs.push(4)
    xs.push(5)
    if let i = find(&xs, 5) {
        println!("at {}", i)
    }
    let i = find(&xs, 9) or 0              // a fallback
    if (find(&xs, 4) or 0) == 0 {          // `or` binds loosest of all: parenthesise it
        println!("first")
    }
    let j = find(&xs, 4) or return         // or leave
    println!("{} {}", i, j)
    if find(&xs, 5) == 1 {                 // equal when it holds that value, false when empty
        println!("second")
    }
}
```

## Errors: `!-> T`

A function that can fail writes `!->`. There is no `Result` type to store, no exceptions, and
no `?` operator: every call is followed by an `or`.

```dz
fn half(n: i32) !-> i32 {
    if n % 2 != 0 {
        return error("{} is odd", n)
    }
    return n / 2
}

fn quarter(n: i32) !-> i32 {
    let h = half(n) or return              // pass the failure on
    return half(h) or return
}

on start() {
    let a = quarter(8) or 0
    let b = quarter(6) or { e ->
        println!("failed: {}", e.message)
        -1
    }
    let c = half(4) or unreachable         // assert it cannot fail
    println!("{} {} {}", a, b, c)
}
```

`or` takes a value, a block `{ … }` or `{ e -> … }`, `return`, `continue`, `break`,
`panic!(…)`, `unreachable` or `ignore`. `on start` may fail too, `on start() !-> void`: its error is
printed, and the exit code is 1.

## A program that keeps running

`on start` alone runs once. A game or a server gives back its state from it, and `dz` calls `on tick`
with that state again and again, until it answers `.Stop`. The state's `drop` is the end. There is no `fn main`.

```dz
struct Game {
    pub frames: i32 = 0
}

on start() -> Game {
    return Game{}
}

on tick(game: &mut Game) -> Flow {
    game.frames += 1
    if game.frames == 3 {
        return .Stop
    }
    return .Continue
}
```

Or a program is on the events of a library, never on both: the program then has no `on start` and no `on tick`. With
the library `sdl`, `on sdl::app_init() !-> Game { … }` opens the window and gives back the state,
`on sdl::app_event(game: &mut Game, ev: &sdl::Event) -> Flow { … }` is told what happened, and
`on sdl::app_iterate(game: &mut Game) -> Flow { … }` draws a frame. `dz api sdl` lists them, each with what it is
given; one shown with `{}` may be left out. To use two libraries that have events, write `on start` and `on tick`, and call
the functions of both. A library declares events so:

```dz
pub events<T> {
    init() !-> T
    frame(state: &mut T) -> Flow
    resized(state: &mut T, w: i32, h: i32) {}
}

on start<T>() !-> T {
    return init<T>()
}

on tick<T>(state: &mut T) -> Flow {
    resized(state, 80, 60)
    return frame(state)
}
```

An event that many threads may run at once, a server's, is lent the state to read: `request(state: &T, req: &Request)` in
`pub events<T: Share>`, handled by `on http::request(app: &App, req: &http::Request)`. Keep what it changes in a `Mutex` or an atomic.

`dz dev` runs such a program and stays: `dz dev reload`, from another terminal, builds what has changed, puts
it in between two ticks with the state kept, and prints the build's errors or what became of it. A type that has
something to do then, such as building a shader again from the text in the code, says so, and most need nothing:

```dz
struct Tone {
    pub hz: f32
}

impl Reload for Tone {
    fn reload(&mut self) {
        self.hz = 440.0
    }
}
```

## Enums, unions and `switch`

`union` is a **tagged** sum type. `switch` is exhaustive and does not fall through.

```dz
enum Team {
    Red
    Blue
}

union Shape {
    Circle { r: f32 }
    Rect { w: f32, h: f32 }
    Empty {}
}

fn area(s: &Shape) -> f32 {
    switch s {
        case Circle(&c) {
            return 3.14 * c.r * c.r
        }
        case Rect(&r) {
            return r.w * r.h
        }
        case Empty {
            return 0.0
        }
    }
}

// An empty variant has braces, `Empty {}`: a bare name in a union, `Circle`, would mean the
// variant carries the struct named `Circle`.
fn color(t: Team) -> i32 {
    return switch t {                      // a switch is a value; a one-value arm is one line
        case Red { 0xff0000 }
        case Blue { 0x0000ff }
    }
}

on start() {
    let team = Team::Blue
    switch team {
        case Red {
            println!("red")
        }
        case Blue {
            println!("blue")
        }
    }
    let s = Shape::Rect{ w: 2.0, h: 3.0 }
    println!("{}", area(&s))
    // `as` turns an enum into a number; every enum has the way back, and its names.
    let back = Team::from_value(1) or Team::Red        // any integer type; `none` when no variant has it
    println!("{} {}", back.name(), color(back))        // also Team::from_name, Team::variants()
}
```

## Traits and generics

A generic body is checked once against its bounds, so it can do only what they promise.

```dz
trait Area {
    fn area(&self) -> f32
}

struct Square {
    pub side: f32
}

impl Area for Square {
    fn area(&self) -> f32 {
        return side * side
    }
}

fn total<T: Area>(xs: &List<T>) -> f32 {
    let mut sum: f32 = 0.0
    for &x in xs {
        sum += x.area()
    }
    return sum
}

on start() {
    let mut xs = List<Square>()
    xs.push(Square{ side: 2.0 })
    println!("{}", total(&xs))
}
```

## Text

`&str` is a view of text; `String` owns it. A literal is a `&str`. `==` compares text, and
`<` and `sort()` order it by its bytes.

```dz
fn shout(name: &str) -> String {
    return format!("{}!", name)
}

on start() {
    let mut s = String("Dazzle")
    s += " primer"                         // appends: a `&str`, a `String` (`format!(…)`) or a `char`
    if s.as_str() == "Dazzle primer" {     // `==` compares the text
        println!("same")
    }
    let loud = shout(s.as_str())
    println!("{} ({} bytes)", loud, loud.as_str().byte_len)
}
```

## Collections

```dz
on start() {
    let mut xs = List<i32>()
    xs.push(3)
    xs.push(1)
    for &mut x in xs {              // change each element
        x *= 10
    }
    for &x in xs {
        println!("{}", x)
    }

    let mut ages = HashMap<String, i32>()
    ages.insert(String("ada"), 36)
    let age = ages.get(&String("ada")) or return    // a `(&i32)?`: the value, or `none`
    println!("{}", age)

    let line = String("go north")
    let mut words = List<&str>()    // views of `line`, kept in a local
    for w in line.split(" ") {
        words.push(w)
    }
    words.sort()
    println!("{} {}", words[0], words.len())
}
```

Also in `std`: `HashSet`, `Deque`, `BinaryHeap`, `BitSet`, `SlotMap` (stable keys, the
usual way to hold entities that refer to each other).

## Memory

There is no garbage collector and no allocator to pass around: the compiler places each value
in the scope's memory, the caller's, or the heap. A value is freed when it dies. `Box<T>`
owns one value on the heap, for a recursive type; `Rc<T>` is shared ownership, `Weak<T>` its
non-owning side. Both are empty when default-made, so reading one takes `or` or `if let`.

```dz
struct Texture {
    pub id: i32
}

struct Sprite {
    pub texture: Rc<Texture>
}

on start() {
    let shared = Rc<Texture>(Texture{ id: 7 })
    let a = Sprite{ texture: shared.clone() }
    if let &t = a.texture {
        println!("{}", t.id)
    }
}
```

A type that must free something itself writes `impl Drop for T`; one that can be copied writes
`impl Clone for T`. Most types need neither.

## Running at once

`parallel for` runs a loop's passes on every core, and `parallel { … }` runs calls side by
side. The compiler refuses anything where one writes what another touches. There is no `Arc`:
`Rc` crosses into both. `spawn` starts a thread; `Mutex<T>` and `Atomic<T>` share.

```dz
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
        total(&xs, &mut a)       // both only read `xs`, and write their own result
        total(&xs, &mut b)
    }
    println!("{} {}", a, b)
}
```

## Tests

```dz
fn double(n: i32) -> i32 {
    return n * 2
}

#[test]
fn doubles() {
    assert(double(2) == 4)
}

// Run with many values, the biggest and the smallest first. A failure prints the smallest it has.
#[test]
fn halves_back(n: i32) {
    if n > 1000 || n < -1000 {
        return
    }
    assert(double(n) / 2 == n)
}

on start() {}
```

## C and C++

`dazzle.toml` describes a C or C++ library and `dz` builds it, from its sources or with its
own CMake (spec §15):

```text
[dependencies]
rl = { cpp = "raylib" }                  # the name code uses: rl::InitWindow(…)

[cpp.libs.raylib]
git          = "https://github.com/raysan5/raylib"   # fetched, pinned in dazzle.lock
version      = "6.0"
root         = "src"                     # or a folder of your own, without `git`
sources      = ["*.c"]
include_dirs = ["."]
import       = ["raylib.h"]
```

A library built by its own CMake, as SDL is, names the folder with its `CMakeLists.txt`
in place of `sources`; `dz` runs it with its own compilers and imports what it installs:

```text
[cpp.libs.sdl3]
git     = "https://github.com/libsdl-org/SDL"
rev     = "829a65d769d935c4852f8159e964312c0957260a"
cmake   = "."
options = { SDL_SHARED = false, SDL_STATIC = true }
import  = ["SDL3/SDL.h"]
```

SDL2's `SDL.h` renames `main` to `SDL_main` unless `SDL_MAIN_HANDLED` is defined, and a
Dazzle program's `main` is C too, so the link fails. Define it for the program's C, and
call `SDL_SetMainReady()` first in `on start`, before `SDL_Init`:

```text
[cpp]
defines = ["SDL_MAIN_HANDLED"]
```

SDL3 renames `main` only where a file includes `SDL_main.h`.

A C++ header is imported too, its classes, overloads and named template instances: the C
reaches them through `extern "C"` wrappers `dz` generates and compiles with a C++
compiler, as `examples/sdl3` does for Dear ImGui (D-0146).

Text for C ends in a zero byte: pass a literal as it is, and a `String` as `name.as_cstr()`
(a `&str` cannot be passed). A raw pointer is `^T` or `^mut T`; reading through one, or calling C that may keep a pointer,
is inside `unsafe { … }`.

A section cited as `§6.7`, here or by an error, is `dz doc §6.7`.

## What is not like C++ or Rust

| You might write | In Dazzle |
|---|---|
| `#include`, `use`, `import` | nothing: `dazzle.toml` names a module's files and dependencies |
| `*p`, `&x` to take an address | `&x` makes a reference, used bare, and is a pointer where one is wanted: `let p: ^i32 = &x` |
| `std::move(x)`, `move(x)` | nothing: a value that owns memory moves when used by value; `.clone()` copies |
| `a = b` copying a vector | `a = b` moves it |
| a `&` field in a struct, lifetimes `<'a>` | only a `view struct` holds references, and there are no lifetimes; a `List<&str>` lives in a local |
| `T!`, `Result<T, E>`, `?`, `try`/`catch` | `!-> T` on the signature, `or` after every call |
| `Option<T>`, `nullptr` as "none" | `T?`, `none`; a lookup's "this or nothing" is `(&T)?` |
| `match`, `case x:` with `break` | `switch` with `case X { … }`, no fallthrough |
| `enum` with data | `union` |
| `static_cast<E>(n)`, an `int` to an enum | `E::from_value(n)`, an `E?`; `as` goes only the other way |
| `Foo::new()`, `__init__` | a constructor named after the struct: `Foo()` |
| `interface`, inheritance first | `trait` and `impl`; a struct may inherit one struct |
| `s.len` or `s.size()` on text | `s.byte_len` for bytes, `s.len()` counts characters |
| `x++` | `x += 1` |
| a sum that wraps: `hash * 31 + c`, `b - '0' > 9` | `hash.wrapping_mul(31).wrapping_add(c)`: a plain sum that does not fit its type panics in a debug build |
| `hp - damage` of two `u8`, held at 0 | `hp.saturating_sub(damage)`; `a.checked_add(b)` is a `T?` |
| the last expression as a function's result | `return`; a block used as a value, an `if`, does give its last expression |
| `bump()` for a method of the same type | `self.bump()`; fields are bare, methods are not |
| `assert!(…)`, `error!(…)` | `assert(…)`, `error(…)`: only macros take `!` |
| `new`, `delete`, `malloc` | values and containers; `Box<T>` for one on the heap |
| `let start = i` to save a `&mut usize`'s value | `let start: usize = i`; untyped, it is another reference and moves with `i` |
| `"\xEE\x83\x97"`, bytes in a string | `"\u{e0d7}"`: a literal holds characters, `\x` only up to `\x7F` |
