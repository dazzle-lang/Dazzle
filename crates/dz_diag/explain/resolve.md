# Name resolution and visibility, DZ03xx

## DZ0301

Nothing in scope has this name: not a local, a parameter, a declaration of this module, nor
an export of a dependency the module lists. The help says where one of that name is, or
which declared name is closest; an editor offers the closest as a fix.

```dz
fn main() {
    let count = 3
    println!("{}", cuont)
}
```

```dz
fn main() {
    let count = 3
    println!("{}", count)
}
```

## DZ0302

A module's declarations share one namespace, whichever files they are in, so two of one
name would make every use of it ambiguous. There is no overloading by parameters (spec
§7.2): give the second its own name, or one function default arguments. A type's variants,
constants and functions are all reached as `T::name`, so they share one namespace the same
way (spec §7.3).

```dz
fn area(w: f32, h: f32) -> f32 {
    return w * h
}

fn area(side: f32) -> f32 {
    return side * side
}

fn main() {
    println!("{}", area(2.0))
}
```

```dz
fn area(w: f32, h: f32) -> f32 {
    return w * h
}

fn square_area(side: f32) -> f32 {
    return side * side
}

fn main() {
    println!("{}", square_area(2.0))
}
```

## DZ0303

A module can name only the modules its `dazzle.toml` lists under `[dependencies]` (spec
§3.2). The standard library is one module, `std`; it has no submodules to import.

```dz
import std::physics as physics

fn main() {}
```

```dz
fn main() {
    let v = std::Vec2{ x: 1.0, y: 2.0 }
    println!("{}", v.x)
}
```

## DZ0304

A declaration without `pub` belongs to its module (spec §4). From outside, only what the
module exports can be named — here, a helper the standard library keeps to itself.

```dz
fn main() {
    let h = std::key_hash(&3)
}
```

```dz
fn main() {
    let h = 3.hash()
    println!("{}", h)
}
```

## DZ0305

The path names a type or module that exists, but the last segment is not one of its
members: no such variant, associated function or constant.

```dz
enum Dir {
    Up
    Down
}

fn main() {
    let d = Dir::Left
}
```

```dz
enum Dir {
    Up
    Down
}

fn main() {
    let d = Dir::Up
    println!("{}", d as i32)
}
```

## DZ0306

A name means one thing in a scope (spec §7.1): a second `let` of the same name in the same
block would make the code above and below it read the name differently. Assign to a `let
mut` instead, or give the new value its own name.

```dz
fn main() {
    let hp = 10
    let hp = hp - 3
    println!("{}", hp)
}
```

```dz
fn main() {
    let hp = 10
    let damaged = hp - 3
    println!("{}", damaged)
}
```

## DZ0307

An `import` that nothing uses is a warning: it says the file depends on something it does
not.

```dz
import std::{ Vec3 }

fn main() {
    println!("{}", 1)
}
```

```dz
import std::{ Vec3 }

fn main() {
    let up = Vec3{ x: 0.0, y: 1.0, z: 0.0 }
    println!("{}", up.y)
}
```

## DZ0308

Two imports in one file bring in the same name, so it would mean two things. Import it once,
or rename one with `as`.

```dz
import std::{ Vec2 }
import std::{ Vec2 }

fn main() {
    let v = Vec2{ x: 1.0, y: 2.0 }
    println!("{}", v.x)
}
```

```dz
import std::{ Vec2 }

fn main() {
    let v = Vec2{ x: 1.0, y: 2.0 }
    println!("{}", v.x)
}
```

## DZ0309

`#if` reads build flags, and a flag must be registered: one of the built-in ones — `DEBUG`,
`RELEASE`, `SHIPPING`, `OS_WINDOWS`, `OS_LINUX`, `OS_MACOS` — or declared under `[flags]` in a
`dazzle.toml` (spec §12.10). An unregistered flag is refused rather than read as off, which
is what turns a misspelling into a silently dead branch.

```dz
fn main() {
    #if DEBUGG {
        println!("checks on")
    }
}
```

```dz
fn main() {
    #if DEBUG {
        println!("checks on")
    }
}
```

## DZ0310

Two dependencies opened with `open = true` both export this name, so the bare name could
mean either. Qualify it — `engine::Vec2` — or choose one for the whole module in
`dazzle.toml`: `[names] Vec2 = "std"` (spec §3.2).

No example: it takes two dependencies, each a module with its own `dazzle.toml`.

## DZ0311

A `pub` declaration is part of the module's interface, so every type in its signature must
be nameable by the module's users — and a private dependency's types are not (spec §3.2).
Make the dependency `pub = true`, or keep the declaration private.

No example: it takes a dependency, a module with its own `dazzle.toml`.

## DZ0312

Since r50 a module's dependencies are listed in `dazzle.toml`, and every file can name them
by their key; `import m` alone and `import cpp` are gone. A file still writes `import m::{
A, B }` or `import m as x` for an exception of its own.

```dz
import std

fn main() {}
```

```dz
fn main() {
    let v = std::Vec2{ x: 1.0, y: 2.0 }
    println!("{}", v.x)
}
```

## DZ0313

A dependency in `[dependencies]` that nothing in the module names is a warning: the
manifest claims a dependency the code does not have.

No example: the mistake is in `dazzle.toml`, which every example here shares.

## DZ0314

Dazzle's attributes are the ones spec §12.8 lists — `#[test]`, `#[bench]`,
`#[thread_local]` among them. An unknown one is an error rather than ignored, so a
misspelt `#[test]` is not a test that silently never runs.

```dz
#[tset]
fn adds() {
    assert(1 + 1 == 2)
}

fn main() {}
```

```dz
#[test]
fn adds() {
    assert(1 + 1 == 2)
}

fn main() {}
```

## DZ0315

The attribute exists but does not apply here: `#[test]` and `#[bench]` go on functions,
`#[thread_local]` on a `static`, `#[inline]` on a function or method that has a body to
show its callers, `#[export]` on a function of a library, which is what C can call (spec
§15.5). Each is written once, and takes no arguments except `#[review("…")]`, which takes one
text, what is still to be decided (D-0173), and `#[export(c)]`, which says what `#[export]`
does.

```dz
#[thread_local]
fn count() -> i32 {
    return 1
}

fn main() {}
```

```dz
#[thread_local]
static COUNT: i32 = 1

fn main() {}
```

## DZ0316

The specification describes the attribute, but the compiler does not implement it yet, so
it is refused rather than quietly doing nothing.

```dz
#[packed]
struct Header {
    pub tag: u8 = 0
    pub size: u32 = 0
}

fn main() {}
```

```dz
struct Header {
    pub tag: u8 = 0
    pub size: u32 = 0
}

fn main() {}
```

## DZ0317

An `extern fn`'s body is C++ that the compiler supplies, which is how the standard library
reaches the operating system (spec §7.2). A program reaches C and C++ through a `cpp`
dependency instead (spec §15.1).

```dz
extern fn monotonic_nanos() -> u64

fn main() {
    println!("{}", monotonic_nanos())
}
```

```dz
fn main() {
    let t = Instant::now()
    println!("{}", t.elapsed().as_secs_f64() >= 0.0)
}
```

## DZ0318

`imgui = { cpp = "imgui", namespaces = ["ImGui"] }` names the header's namespace `ImGui`
bare in every file of the module: `ImGui::Begin` rather than `imgui::ImGui::Begin` (spec
§15.2). The name has to be free. A dependency key, a declaration of the module, a
`[names]` choice or another namespace named so that is already called `ImGui` would make
`ImGui::` mean two things, so it is an error rather than one of them quietly winning.
Rename the declaration or the dependency key, or leave the namespace written in full.

No example: the mistake is in `dazzle.toml`, which every example here shares.

## DZ0319

`imgui::ImGui::Begin` is valid, and so is `ImGui::Begin` once the manifest names the
namespace bare with `namespaces = ["ImGui"]` (spec §15.2). The short form is the one a
project should converge on, so the long one is a hint, and `dz fix` drops the key. It is
not given where the bare name means something else in the file, or for a module alias an
`import` chose.

No example: it needs a C++ header and a `dazzle.toml` naming its namespace, which a
single-file example does not have.

## DZ0320

A struct's methods are written in its body, or in `impl World { … }` blocks in any file of
the module that declares it, so a type is read in one module and its privacy means what it
says (spec §7.3). A type of another module, a dependency's or `std`'s, gains methods through
a trait instead: declare one, and `impl` it for the type.

```dz
impl String {
    pub fn shout(&self) -> String {
        return format!("{}!", self)
    }
}

fn main() {
    println!("{}", String("hi"))
}
```

```dz
trait Shout {
    fn shout(&self) -> String
}

impl Shout for String {
    fn shout(&self) -> String {
        return format!("{}!", self)
    }
}

fn main() {
    println!("{}", String("hi").shout())
}
```

## DZ0321

Only a struct's methods may be written outside its body (spec §7.3). A union's are few, and stay
in the body with the variants they switch on. An enum has none of its own: a trait gives it
methods, as it may any type (spec §7.6).

```dz
enum Dir {
    North
    South
}

impl Dir {
    pub fn flipped(&self) -> Dir {
        switch self {
            case North { Dir::South }
            case South { Dir::North }
        }
    }
}

fn main() {
    println!("{}", Dir::North == Dir::South)
}
```

```dz
enum Dir {
    North
    South
}

trait Turn {
    fn flipped(&self) -> Self
}

impl Turn for Dir {
    fn flipped(&self) -> Dir {
        return switch self {
            case North { Dir::South }
            case South { Dir::North }
        }
    }
}

fn main() {
    println!("{}", Dir::North.flipped() == Dir::South)
}
```

## DZ0322

An `impl` block holds a struct's plain methods and associated functions (spec §7.3). What
shapes the type, its fields, ties, constructors and constants, and the `virtual` and
`override` methods that give it a table of methods, is written in its body, where a reader
of the type looks for it.

```dz
struct Counter {
    m_n: i32
}

impl Counter {
    m_step: i32

    pub fn bump(&mut self) {
        m_n += 1
    }
}

fn main() {
    let mut c = Counter{}
    c.bump()
}
```

```dz
struct Counter {
    m_n: i32
    m_step: i32 = 1
}

impl Counter {
    pub fn bump(&mut self) {
        m_n += m_step
    }
}

fn main() {
    let mut c = Counter{}
    c.bump()
}
```

## DZ0323

A block's methods are the struct's own, generic over its parameters: it repeats them, by the
same names and in the same order, `impl<T> Grid<T> { … }` (spec §7.3). Their bounds are the
ones the struct declares, so the block writes none of its own; a method generic over more
types says so itself, `fn map<U>(…)`.

```dz
struct Pair<T> {
    pub a: T
    pub b: T
}

impl<U> Pair<U> {
    pub fn first(&self) -> &U in self.a {
        return &a
    }
}

fn main() {
    let p = Pair<i32>{ a: 1, b: 2 }
    println!("{}", p.a)
}
```

```dz
struct Pair<T> {
    pub a: T
    pub b: T
}

impl<T> Pair<T> {
    pub fn first(&self) -> &T in self.a {
        return &a
    }
}

fn main() {
    let p = Pair<i32>{ a: 1, b: 2 }
    println!("{}", p.first())
}
```

## DZ0324

The calls of `parallel { … }` all start before any of them has finished, so what one line's
`let` binds is not there for another line: it is bound after the block (spec §22.3). A call
that needs another's result is made after the block.

```dz
fn count(xs: &List<i32>) -> i32 {
    return xs.len() as i32
}

fn twice(n: i32) -> i32 {
    return n * 2
}

fn main() {
    let xs = List<i32>()
    parallel {
        let n = count(&xs)
        let d = twice(n)
    }
    println!("{}", d)
}
```

```dz
fn count(xs: &List<i32>) -> i32 {
    return xs.len() as i32
}

fn twice(n: i32) -> i32 {
    return n * 2
}

fn main() {
    let xs = List<i32>()
    parallel {
        let n = count(&xs)
    }
    let d = twice(n)
    println!("{}", d)
}
```

## DZ0325

A function body may declare a `fn`, a `struct`, a `union`, an `enum`, a `const`, and an
`impl` for a type declared in the same block (D-0172). A `trait`, a `static`, a `macro` and
an `extern` function are about the module, so they are declared at module level; a local
declaration takes no `pub`, since nothing outside its block can name it.

```dz
fn main() {
    trait Named {
        fn name(&self) -> String
    }
    println!("none")
}
```

```dz
trait Named {
    fn name(&self) -> String
}

fn main() {
    println!("none")
}
```

## DZ0326

D-0172 lets a local function use the locals of the function around it, borrowing them at
each call; that part is not built yet (T-0675). Until it is, a local function takes what it
needs as parameters. `Self` of a method around a local declaration, and a local function or
`const` that uses the enclosing function's type parameters as well as declaring its own, are
not built yet either (T-0677): name the type, or declare the function at module level.

```dz
fn main() {
    let base = 10
    fn add(x: i64) -> i64 {
        return base + x
    }
    println!("{}", add(1))
}
```

```dz
fn main() {
    let base = 10
    fn add(base: i64, x: i64) -> i64 {
        return base + x
    }
    println!("{}", add(base, 1))
}
```

## DZ0327

A function marked `#[review("…")]` is part of a binding that `dz bind` generated, or that a
person is still writing, and what makes it safe to call is not decided yet: who frees what
it returns, say, or how many elements a pointer it takes points at. The text after the error
says what is to be decided. A program cannot call it until the binding's author has decided,
made the function safe and removed the marker (D-0173). Call something else meanwhile, or
review the function in the binding.

No example: it takes two modules, the binding that marks the function and the program that
calls it.

## DZ0328

The module being checked has a function under `#[review("…")]`, one warning for each: the
list of warnings is the review still to do, so no one has to find the markers by reading the
code (D-0173). Decide what the text asks, make the function safe, and remove the marker. A
program that depends on the module is not told of them, only of a call to one (DZ0327).

```dz
#[review("`twice` may overflow: check what the library does")]
pub fn twice(x: i32) -> i32 {
    return x * 2
}

fn main() {
    println!("{}", twice(2))
}
```

```dz
pub fn twice(x: i32) -> i32 {
    return x * 2
}

fn main() {
    println!("{}", twice(2))
}
```
