# 9. Errors and absence

Three different things can fail to give you a value, and Dazzle gives them one handling
construct, the `or` clause (§9.4):

| Source | Written | Carries on failure |
|---|---|---|
| an optional value | `T?` | nothing |
| a fallible call | `fn f(…) !-> T` | an `Error` |
| a pointer | `^T` | nothing |

**`T?` is a type; `!` is a signature marker and never a type.** There is no `T!` to store in
a field, annotate a `let` with, or point at. The asymmetry is deliberate: an optional is a
shape of data, and a failure is control flow, so the notation keeps them apart. (D-0007)
A function type is a signature, so it carries the marker as a function
does, `fn(&str) !-> i32`, and a call through a value of it is a fallible call (§8.1).

## 9.1 Producing them

In a function returning `T?` or marked `!->`, returning a plain `T` **is** the success case;
there is no wrapping step. The failure case has its own literal: `none` for an optional,
`error(...)` for a fallible function.

```dz
pub enum ErrorCode : u32 { NotFound = 1, OutOfRange }

pub struct Player {
    pub id: i32
    pub hp: i32
}

pub struct World {
    pub players: List<Player>

    pub fn find_player(&self, id: i32) -> (&Player)? in self.players@items {
        for &p in players {
            if p.id == id { return p }
        }
        return none
    }
}

fn checked_hp(hp: i32) !-> i32 {
    if hp < 0 {
        return error("negative hp")
    }
    if hp > 1000 {
        return error(ErrorCode::OutOfRange, "hp {} is past the limit", hp)
    }
    return hp
}
```

- **A `T` becomes a `T?` wherever a `T?` is expected**: `let hp: i32? = 100`, an argument to
  a `T?` parameter, an assignment, and the arms of an `if` or `switch` whose other arms are
  `T?` or `none`. So `if alive { 100 } else { none }` is an `i32?`. A `T?` never becomes a
  `T` without `or`. (D-0053)
- **A literal is read as what the optional holds**: `(5, 7)` where a `(i64, f32)?` is wanted, `[1, 2]` for a
  `([2]i64)?`, `&[1, 2]` for a `(&[]i64)?`, `"x"` for a `(const &cstr)?`, and a closure for a `(view fn(i32) -> i64)?`. (T-1528)
- **A `T?` becomes a `U?` only where one is the other as it is.** A `([2]i32)?` is no `(&[]i32)?`: a slice refers to an array that
  is somewhere, so take the array first, `if let &a = o`. (T-1530)
- `none` is a keyword literal, valid only where a `T?` is expected (`DZ0521` elsewhere).
- `error(...)` builds an `Error`, and is valid only in a `!->` function (`DZ0516` elsewhere).
  It takes an optional code, a format string, and arguments (§12.9), which it formats into
  the error's message as `format!` would. The message is placed where the caller keeps the
  error (§9.2), and one that fits inside a `String`, fifteen bytes, allocates nothing.
- A lookup that returns "the thing or nothing" returns `(&T)?`, a reference or nothing, tied
  to what it looked in. It is an optional like any other (§5.6, D-0138). `^T` is C's pointer.

## 9.2 The `Error` type

What a failed `!->` call carries:

```dz
pub struct Error {
    pub code:     u32 = 0            // 0 = unspecified; use your own enum `as u32`
    pub message:  String             // what went wrong, as `error(...)` formatted it
    pub location: SourceLocation     // where the error was created
}
```

It is the standard library's struct, `std::Error`, and like `String` it is in scope
everywhere with no import, because `or { e -> … }` binds one. It is 40 bytes on a 64-bit
target and 24 on a 32-bit one, with no vtable. The location is `#location`'s constant
(§12.7), held as its address, so `e.location.line` reads it directly: an error tells you where
it came from at no run-time cost, which is most of what a stack trace would have given you.

**An error owns its message, as any struct owns a `String` field** (T-0617). An error is a
value like any other: it can be kept in a `List<Error>`, moved, assigned, and handed to
another thread, and its message is always its own. The message is placed by the rules that
place any value (§14.6): where the caller keeps the error, so an error made and handled on
each pass of a loop is in that pass's region, an error propagated with `or return` goes where
the caller's caller keeps it, and one pushed into a list goes where the list's elements are.
An error the program does not keep is dropped with its message; a program that makes no
error pays nothing. A call is placed where its value goes, so one whose value stays in the
body while `or return` hands its error on, `let text = File::read_text(path) or return` in
a loop, has its message copied out, once, where the caller keeps the error.

`error(...)` takes any argument with a `Format` (§12.9), and the message is a `String` the
program may assign to, `e.message = String::from("…")`, or build an `Error` with a literal of
its own: `Error{ code: 3, message: format!("{} of {}", n, total), location: #location }`.
A location left out names no place (§12.7).

`SourceLocation` is provided by the language, not by the standard library: its name is in
scope everywhere with no import, like `bool` and `i32`, and it is the only struct with that
status.

Domain-specific codes are ordinary enums, and `error(...)` takes one as its code:

```dz
pub enum ErrorCode : u32 { NotFound = 1, BadMagic, UnsupportedVersion, OutOfMemory }

fn find_asset(path: &str) !-> i32 {
    return error(ErrorCode::NotFound, "no such asset: {}", path)
}
```

> **Typed errors are deliberately not supported.** A fallible signature always carries
> `Error`; there is no per-call error type. This is what buys the native representation and
> makes propagation free of conversion rules. If exhaustive matching on error kinds is ever
> genuinely needed, the reserved extension syntax is `LoadError!-> Texture`, which can be
> added without breaking anything. (D-0007)

## 9.3 Representation

What each shape costs at run time:

| Shape | Size | Note |
|---|---|---|
| `T?` | `sizeof(T)` + 1, padded | `{ bool has; T value; }`; of a struct, a tuple or a union with a field of four bytes or more, `{ uint32_t has; T value; }`, the same size |
| `!-> T` | a `bool` returned | the function returns whether it succeeded, and writes the `T`, or the 40-byte `Error`, into storage the caller passes |
| `(&T)?` | one pointer | absence is the null bit pattern; nothing added |
| `^T` | one pointer | C's pointer: absence is the null bit pattern |

A "might be there" lookup returns `(&T)?`, which is one pointer, so the check is a null check:
the same code you would have written by hand, with the compiler enforcing that you write it
(§9.4).

## 9.4 The `or` clause

`or` is a postfix binary operator. Its left side is fallible: a `!->` call, a `T?`, a `^T`, or
a handle such as an `Rc` (§14.5). Its right side says what to do when the left side fails. A
`&T?` is read as the optional it refers to, when `T` can be copied (D-0035). A handle gives a
reference to its target, as a pointer does, and keeps the target alive for the rest of the
enclosing block.

```dz
let volume = parse_volume(text)     or 50                    // fall back
let config = load_config(&path)     or return                // propagate
let player = world.find_player(id)  or continue              // diverge
let best   = scores.first()         or panic!("no scores")   // assert
let backup = load_config(&path)     or { e ->                // handle
    eprintln!("config: {} ({}:{})", e.message, e.location.file, e.location.line)
    Config{}
}
File::write_text(&path, "saved")    or ignore                // deliberately drop
```

**The single rule: an `or` clause must either produce a `T` or diverge.** Everything above is
an instance of it. One clause more is allowed where the left side is a `T?`: another `T?`, which
leaves the question open, as below. The clause forms are:

| Form | Meaning |
|---|---|
| *expression* | the fallback value; must be a `T` |
| `{ … }` | a block whose final expression is a `T`, or which diverges |
| `{ e -> … }` | the same, with the `Error` bound to `e` |
| `return` | propagate the failure (§9.5) |
| `return expr` / `break` / `continue` | ordinary divergence |
| `panic!("…")` | abort (§9.8) |
| `unreachable` | assert non-failure; see below |
| `ignore` | statement position only; discards the value |

- The error binding must be named explicitly. There is no implicit `it`.
- On a `T?` or a `^T` there is no payload, so `{ e -> … }` is an error (`DZ0523`); write
  `{ … }`.
- **Where the left side gives a reference and the fallback is a value, the `or` gives a copy**,
  for plain data: `m.get(&k) or 0`, `xs.first() or 0`, `names.get(&k) or "none"` where the
  values are `const &str`, and `e.health or 7` on a `Box<i32>`. A fallback that is a reference
  gives a reference: `xs.first() or &spare`. What is not plain data is not copied silently, so
  `names.first() or String("none")` is an error (`DZ0523`): clone it. (D-0189)
- `or` binds looser than `||` and tighter than assignment, and reads from the left (§11.1).

**`a or b` where both are a `T?` is a `T?`**: the first that holds a value, and `none` where
neither does. So a chain takes the first there is, and its last clause says what to do without
one:

```dz
fn target(near: i32?, seen: i32?) -> i32? {
    return near or seen                       // an `i32?` still
}

on start() {
    println!("{}", target(none, 3) or 0)      // 3
    let id = target(none, none) or target(4, none) or return
    println!("{}", id)                        // 4
}
```

Each side runs only when those before it held nothing, and the value that is taken is moved, as
any other is. A chain goes on only while a value may still be absent: in `a or 0 or 1` the first
`or` has given one already, so nothing is left for the second (`DZ0211`). (D-0215)

**A fallback that is a `!->` call** gets its own clause, which is what the block form is for:

```dz
let config = load_config(&path) or { load_config(&default_path) or Config{} }
```

Read it outside-in: try the first path; if that fails, try the default; if that fails too,
use the defaults. Each fallible call has exactly one clause, which is given its `Error`, and the
nesting is visible rather than inferred from precedence. A flat chain, `load_config(&path) or
load_config(&default_path) or Config{}`, would lose the first `Error` with nothing said, so it is
rejected (`DZ0510`).

### `or unreachable`

`or unreachable` asserts that the failure cannot happen. If it does, the program panics with a
`#location`, in every build: the cost is a predictable branch, about what a bounds check
costs. Inside an `unsafe` block, release and shipping builds
instead tell the C compiler the failure path is never taken, and reaching it there is
undefined behaviour. That is the escape hatch for hot paths where the check is provably
redundant, and like every unchecked thing it is written where `grep` finds it:

```dz
let i = scores.index_of(&best) or unreachable              // a panic naming this line, if it fails
let j = unsafe { scores.index_of(&best) or unreachable }   // checked in debug, free in release
```

See D-0020 and D-0094 (point 4).

### `or ignore`

`or ignore` is for statement position only, because it neither produces a `T` nor diverges,
and so has nothing to bind:

```dz
let path = Path("save.txt")
File::write_text(&path, "saved") or ignore          // ok
let x = File::read_text(&path) or ignore            // error[DZ0524]: `ignore` produces no value
```

`ignore` is also a statement inside a block clause, where it marks a deliberate drop (§9.5):
`f() or { ignore; return }`. It does nothing else, and anywhere but an `or` clause it is an
error (`DZ0911`). A closure is a body of its own, so an `ignore` in one belongs to no clause
around it. (D-0019)

### `if let`

`if let` is for when both outcomes carry on: "do this if it is there, that if it is not, then
continue". An `or` clause cannot say that, since it must produce a value or diverge:

```dz
if let p = world.find_player(7) {
    println!("found {}", p.hp)        // p: &Player
} else {
    println!("not found")
}
```

**The binding holds the value as a `for` or `case` binding holds its element** (§10.3,
§10.4), whatever the subject: a `T?`, a `&T?`, a `^T`, or a handle (§14.5).

```dz sketch
if let v = p { … }          // v: T, a copy that cannot be changed (`mut v`: one that can)
if let &v = p { … }         // v: &T, refers to the value where it lives
if let &mut v = p { … }     // v: &mut T, and writes land there
```

- **`v`** is a copy, so `T` must be copyable where the value lives somewhere else: behind a
  pointer, a reference or a handle (`DZ0402`, with `&v` as the help). Out of an optional the
  `if let` owns, such as a call's result, it is the value itself, moved. Out of a `(&T)?` it
  is the `&T` (§5.6).
- **`&v`** refers to the value in place; nothing is copied.
- **`&mut v`** needs something writable: a `^mut T`, a `&mut T?`, or an optional or handle in
  a place that may be written, such as a `let mut` or a field through `&mut self` (`DZ0507`).

**The binding is a pattern, as `let`'s is** (§10.1): a tuple of names taken apart, `_` for a
part not wanted, a tuple inside a tuple, and `mut` before it for every name or before one. `if let (name,
args) = line.split_once(" ") { … }` takes the command and its arguments out of the `(&str,
&str)?` in one step. A pattern takes its parts by value. `&` and `&mut` name one value, so `if
let &(a, b)` is refused (`DZ0207`); refer to the whole instead, `if let &p = … { p.0 }`. A
pattern of the wrong shape for what is inside is `DZ0501`.

So `if let &mut p = ptr` is the checked pointer-to-reference conversion of §5.2. The binding
exists in the first block only. `else if` chains as it does for any `if`, and `if let` is an
expression when both blocks produce a value.

`if let` does not take a fallible call (`DZ0529`). Its `else` has no `Error` to hand over, so
the failure would be dropped unseen, which §9.5 exists to prevent; that is `or`'s job. (D-0036, D-0061)

### Comparing an optional

**An optional can be tested without taking the value out**: `m == none` and `m != none`. This
works through a reference to it too: `kept[i] != none` on a `List<Level?>`, whose `kept[i]`
is a reference to the optional, asks whether that element holds one (D-0141).

**An optional equals a value of what it holds** when it holds that value. `wielded == slot`,
for a `usize?` and a `usize`, is `false` when `wielded` is empty, and `!=` is its opposite.
That is for a payload compared as the machine does: a number, `bool`, `char`, an enum or text.
A struct's `Eq` is reached by taking the value out first, with `or`. Nothing else compares a
`T?`, and two optionals have no `==` (`DZ0514`, D-0036). (D-0132)

## 9.5 Propagation: `or return`

Bare `or return` means **propagate the failure**. It is legal only where the enclosing
signature can carry it:

| Left side | Enclosing signature | `or return` |
|---|---|---|
| `!->` call | `!->` | returns the `Error` ✅ |
| `!->` call | anything else | error[DZ0516]: the error has nowhere to go |
| `T?` | `-> U?` | returns `none` ✅ |
| `T?` | `-> void` | returns ✅ (nothing is discarded) |
| `^T` | `-> void` | returns ✅ |
| `^T` | `-> U?` | returns `none` ✅ |

```dz
pub enum ErrorCode : u32 { BadNumber = 1 }

pub struct Config {
    pub volume: i32 = 50
}

pub fn load_config(path: &Path) !-> Config {
    let text = File::read_text(path) or return
    let volume = text.as_str().parse_i64() or {
        return error(ErrorCode::BadNumber, "not a number: {}", text.as_str())
    }
    return Config{ volume: volume as i32 }
}
```

**`return g()`, inside a `!->` function, passes on whatever `g` gives**, its failure or its value, as
`return g() or return` does. The value is held to the function's type as any other is (`DZ0501`): a
`!-> i32` is not passed on from a `!-> i64`. (T-1092)

Reserving bare `or return` for propagation keeps "I passed this up" and "I threw this away"
from sharing a spelling. A function that cannot fail, and wants to stop when a call fails,
writes the discard out:

```dz
fn update_hud(path: &Path) {
    let quiet = load_config(path) or { ignore; return }                             // explicit drop
    let loud  = load_config(path) or { e -> eprintln!("{}", e.message); return }   // better
}
```

A clause that binds and uses the error is plainly deliberate, so neither form warns. (D-0008)

**A block clause that is given an `Error` and leaves by `return`, but neither binds the error
nor says `ignore`, drops the error without saying so, and warns** (`DZ0912`). In a `!->`
function it is the trap the braces set: `f() or return` passes the error on, while `f() or {
return }` returns success with the error gone. A `T?` or a `^T` has no error to drop, and a
fallback value, `or { 0 }`, is not a `return`, so neither warns. (D-0019)

## 9.6 Fallback

The most common thing game code does with a failure is substitute something and keep
rendering, so that is the cheapest clause to write:

```dz
let volume = parse_volume(text) or 50
let config = load_config(&path) or Config{}
let player = world.find_player(id) or return
```

A volume that does not parse becomes 50, a missing config becomes the defaults, a missing
texture becomes the pink checkerboard, and the frame keeps going.

## 9.7 Consumption

**A fallible call must be consumed in the statement in which it appears** (`DZ0510`). There is
no `T!` type, so there is nowhere else for the value to go.

```dz
fn report(n: usize) { println!("{}", n) }
fn save(file: &mut File, data: &[]u8, buf: &mut []u8) !-> void {
    file.write(data)                        // error[DZ0510]: fallible call not consumed
    file.write(data) or ignore              // ok: explicitly dropped
    file.write(data) or return              // ok: propagated
    let n = file.read(buf) or 0             // ok: handled
    report(file.read(buf) or return)        // ok: `or` is an expression
}
```

`T?` and `^T` are ordinary values and are not subject to this rule: they may be stored,
passed and returned freely. A `T?` nothing reads is a warning of the same code, `unused
`i32?``, and builds. The rule exists because a fallible call carries an `Error` that
someone has to look at, and a result that outlived its statement could be forgotten before
anyone did.

## 9.8 What is *not* an error: panics

Most things that go wrong in a game are not recoverable, and should not be modelled as
errors. `panic!("...")` aborts with a message, a `SourceLocation`, and, in a debug build, the
stack: each function running on the thread, innermost first, with the line it had reached,
`std`'s functions among them. An optimised build prints no stack, and pays nothing for one.
It formats as `println!` does (§12.9), but without allocating, since the allocators panic too;
so a message longer than a few hundred bytes is cut.

**A panic is the last line of the program's log** (§12.9), as `LogLevel::Panic`, above `error`. It is
written to standard error first, whatever the log's sink is; then a sink of the program's own is
given its text, the message and the stack under it, and its place; then the profile's report is
written (§16.7), and the program ends. A sink that keeps lines to write later writes them out then.
Whatever it does, the program ends: if it panics itself, or waits more than a second for a lock the
panicking code held. A stack overflow, below, is told to standard error alone: there is no stack
left to run a sink on.

The location is the `panic!`'s own line, unless a `SourceLocation` is passed as the **last
argument**, after the format arguments: `panic!("missing {}", what, loc)`. That is how a
helper reports its caller's line: it takes `loc: SourceLocation = #location` (§12.7) and hands
it on. A `SourceLocation` cannot be formatted, so it is never mistaken for a value.
`assert(cond, msg = "")` is the standard library's helper of this kind.

```dz
fn need(what: &str, loc: SourceLocation = #location) {
    if what == "" {
        panic!("missing {}", what, loc)     // reports the caller's line
    }
}

on start() {
    need("config")
    assert(1 < 2)
}
```

**Panics are for** out-of-bounds indexing, failed assertions, exhausted fixed-size pools, and
violated invariants. Running out of stack is one too, from a recursion with no end or a frame
too large: `panic: stack overflow`, on the main thread and on any thread `spawn` starts
(§1.1). It has no location, because what reports it runs on a stack of its own, after the
thread's has run out. **Errors are for** I/O, parsing, user-supplied data, and anything
crossing a boundary you do not control.

**Running out of memory is a panic.** An allocator's `alloc` returns `^mut u8` and panics
when it cannot have the memory (§14), so a `push` that has to grow, a `String` that has to
grow, and a `Box` all panic then too. There is no fallible allocation: making every
allocation fallible would put `or return` on every line of `Buffer` for a case that, on a PC
game, means the process is already dead, and on a system that promises memory before it has
it, as Linux does, the failure comes at a write, where no check can see it. A program that
reads a size from outside, as a file's header, checks it against what it will spend before
allocating.

A panic is a call into the Dazzle runtime (§16.4), which ends the process. There is no
unwinding, so nothing a program calls needs exceptions.

## 9.9 Reserved: `collect`

`collect` is reserved as a fourth clause, for accumulating failures rather than acting on each
one: batch validation, asset manifests, anything where you want every error rather than the
first.

```dz sketch
let mut errs: List<Error>
for path in manifest { load_asset(path) collect errs }
```

Nothing in this section forecloses it, because it is another eliminator rather than a new
type. It is not built. (D-0018)
