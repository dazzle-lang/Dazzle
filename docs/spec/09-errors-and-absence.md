# 9. Errors and absence

Three different things can fail to give you a value, and Dazzle gives them one handling
construct:

| Source | Written | Carries on failure |
|---|---|---|
| an optional value | `T?` | nothing |
| a fallible call | `fn f(…) !-> T` | an `Error` |
| a pointer | `^T` | nothing |

`T?` is a **type**. `!` is a **signature marker** and never a type — there is no `T!` to
store in a field, annotate a `let` with, or point at. That asymmetry is deliberate: an
optional is a data shape, a failure is control flow, and the notation now says so.
`[DECIDED — 18.7]` A function type is a signature, so it carries the marker as one does,
`fn(&str) !-> i32`, and a call through a value of it is a fallible call (§8.1).

## 9.1 Producing them

In a function returning `T?` or marked `!->`, returning a plain `T` **is** the success case;
there is no wrapping step. The failure case has its own literal:

```dz
fn find_player(&mut self, id: EntityId) -> ^Player in self.m_players@items {
    for &mut p in m_players {
        if p.id == id { return &p }
    }
    return null
}

fn read_header(f: &mut File) !-> Header {
    let mut h: Header
    if f.read_into(&mut h) < Header::size {
        return error("truncated header")
    }
    if h.magic != LEVEL_MAGIC {
        return error(ErrorCode::BadMagic, "bad magic 0x{:x}", h.magic)
    }
    return h
}
```

- The same conversion happens **wherever a `T?` is expected**: `let hp: i32? = 100`, an
  argument to a `T?` parameter, an assignment, and the arms of an `if` or `switch` whose
  other arms are `T?` or `none` — `if alive { 100 } else { none }` is an `i32?`. A `T?` never
  becomes a `T` without `or`. `[DECIDED — §18.53]`
- `none` is a keyword literal, valid only where a `T?` is expected.
- `error(...)` builds an `Error`, and is valid only in a `!->` function. It takes an
  optional code, a format string, and arguments (§12.9). **It never allocates.**
- A lookup that returns "the thing or nothing" returns `(&T)?`, a reference or nothing, tied
  to what it looked in: an optional like any other, and one pointer underneath (§5.6,
  D-0138). `^T` is C's pointer.

## 9.2 The `Error` type

```dz
pub struct Error {
    pub code:     u32                // 0 = unspecified; use your own enum `as u32`
    pub message:  &str               // static storage, or a formatted temp
    pub location: &SourceLocation    // where the error was created; static storage
}
```

32 bytes, no allocation, no heap, no vtable. The location is a reference into static storage
filled in by `#location` (§12.7) — `e.location.line` reads it directly — so an error tells you
where it came from at zero runtime cost, which is most of what a stack trace would have given
you, for free. It is the one reference the language stores in a struct: §18.3 bans that
because a stored reference could outlive what it points at, and a location lives in static
storage for the whole run of the program. User structs still cannot. `[DECIDED — §18.30]`

**`error(...)` keeps four errors' messages at once.** Since it never allocates, the text it
formats and the location it records go into one of four static slots, and the fifth error
built takes the oldest one's slot. So an `Error` held while four newer ones are built no longer
has its own message or location: reading either panics, in every build but a shipping one,
which reads whatever the slot now holds. A message the program assigned (`e.message =
"…"`) is its own and is never checked; `code` is always the error's. **What is assigned is
static text** — a literal, a `const`, a `const &str`, or another error's message — since an
error outlives the call that made it and may be held anywhere: text in a `String`, or a `&str`
a caller passed, is refused (DZ0435). Other text goes in through `error(code, "{}", text)`,
which copies it into the slot. Code that collects
errors to report later copies what it needs out of each, `String::from(e.message)` say, as
it goes.

**`Error` and `SourceLocation` are provided by the language, not by the stdlib.** Both names
are in scope everywhere with no import, like `bool` and `i32`, because `or { e -> … }` binds
one and there is nowhere for an import to come from. They are the only two structs with that
status. `[DECIDED]`

Domain-specific codes are ordinary enums:

```dz
pub enum ErrorCode : u32 { NotFound = 1, BadMagic, UnsupportedVersion, OutOfMemory }

return error(ErrorCode::NotFound, "no such asset: {}", path)
```

> **Typed errors are deliberately not supported.** A fallible signature always carries
> `Error`; there is no per-call error type. This is what buys the native representation and
> makes propagation free of conversion rules. If exhaustive matching on error kinds is ever
> genuinely needed, the reserved extension syntax is `LoadError!-> Texture`, which can be
> added without breaking anything. `[DECIDED — §18.7]`

## 9.3 Representation

| Shape | Size | Note |
|---|---|---|
| `T?` | `sizeof(T)` + 1, padded | `{ T value; bool has; }` |
| `!-> T` | `max(sizeof(T), 32)` + tag | `{ u8 tag; union { T value; Error error; } }`, returned by value |
| `(&T)?` | one pointer | absence is the null bit pattern; nothing added |
| `^T` | one pointer | C's pointer: absence is the null bit pattern |

A "might be there" lookup returns `(&T)?`, which is one pointer, so the check is a null
check — the same code you would have written by hand, with the compiler enforcing that you
write it (§9.4).

## 9.4 The `or` clause

`or` is a postfix binary operator whose left side is fallible — a `!->` call, a `T?`, a
`^T`, or a handle such as an `Rc` (§14.5) — and whose right side says what to do when it
fails. A `&T?` is read as the optional it refers to, when `T` can be copied (§18.35); a
handle gives a reference to its target, as a pointer does, and keeps the target alive for
the rest of the enclosing block.

```dz
let tex  = load_texture(path) or Textures::Missing            // fall back
let f    = File::open(path)   or return                       // propagate
let hp   = find_player(id)    or continue                     // diverge
let btn  = ctx.btn            or panic!("no button")           // assert
let cfg  = load_config()      or { e ->                       // handle
    log::warn("config: {} ({}:{})", e.message, e.location.file, e.location.line)
    Config{}
}
file.write(data) or ignore                                    // deliberately drop
```

**The single rule: an `or` clause must either produce a `T` or diverge.** Everything above
is an instance of it. The clause forms are:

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

- The error binding must be named explicitly. There is no implicit `it`. `[PROPOSED]`
- On a `T?` or a `^T` there is no payload, so `{ e -> … }` is an error; write `{ … }`.
- `or` binds looser than `||` and tighter than assignment, and is **non-associative**
  (§11.1): `a() or b() or c` is a syntax error, not a fallback chain. The first clause has
  already produced a value or diverged, so a second `or` could only apply to something that
  can no longer fail. Comparison is non-associative for the same reason (§11.1).

**A fallback that can itself fail** gets its own clause, which is what the block form is
for:

```dz
let tex = load(path) or { load(fallback_path) or Textures::Missing }
```

Read outside-in: try `load(path)`; if that fails try `load(fallback_path)`; if that fails
too, use the placeholder. Each fallible call has exactly one clause, and the nesting is
visible rather than inferred from precedence. Flat chaining cannot express this and is
rejected instead of being silently misread. `[DECIDED]`

**`or unreachable`** asserts that the failure cannot happen. When it does, the program
panics with a `#location`, in every build: the cost is a predictable branch, about what a
bounds check costs. Inside `unsafe` — a block, or an `unsafe fn`'s body — release and
shipping builds instead assume the success path (`__builtin_unreachable`), and reaching it
there is undefined behaviour. That is the escape hatch for hot paths where the check is
provably redundant, and like every unchecked thing it is written where `grep` finds it:

```dz
let i = find(&xs, v) or unreachable              // panics, naming this line, if find fails
let i = unsafe { find(&xs, v) or unreachable }   // checked in debug, free in release
```

`[DECIDED — D-0020, revised by D-0094 point 4]`

**`or ignore`** is statement position only, because it neither produces a `T` nor diverges
and so has nothing to bind:

```dz
file.write(data) or ignore              // ok
let x = f() or ignore                   // error[DZ0524]: `ignore` produces no value
```

`ignore` is also a statement inside a block clause, where it marks a deliberate drop
(§9.5): `f() or { ignore; return }`. It does nothing else, and anywhere but an `or` clause it
is an error (`DZ0911`). A closure is a body of its own, so an `ignore` in one belongs to no
clause around it. `[DECIDED — D-0019]`

**`if let`** is for when both outcomes carry on — "do this if it is there, that if it is
not, then continue" — which an `or` clause cannot say, since it must produce a value or
diverge:

```dz
if let m = find_movie(&mut list, "Nemo") {
    println!("found {}", m.id)        // m: Movie
} else {
    println!("not found")
}
```

**The binding holds the value as a `for` or `case` binding holds its element** (§10.3,
§10.4), whatever the subject — a `T?`, a `&T?`, a `^T`, or a handle (§14.5):

```dz
if let v = p { … }          // v: T, a copy that cannot be changed (`mut v`: one that can)
if let &v = p { … }         // v: &T, refers to the value where it lives
if let &mut v = p { … }     // v: &mut T, and writes land there
```

- **`v`** is a copy, so `T` must be copyable where the value lives somewhere else — behind a
  pointer, a reference or a handle (`DZ0403`, with `&v` as the help). Out of an optional
  the `if let` owns, such as a call's result, it is the value itself, moved.
- **`&v`** refers to the value in place; nothing is copied.
- **`&mut v`** needs something writable: a `^mut T`, a `&mut T?`, or an optional or handle
  in a place that may be written — a `let mut`, a field through `&mut self` (`DZ0507`).

**The binding is a pattern, as `let`'s is** (§10.1): a tuple of names taken apart, `_` for a
part not wanted, a tuple inside a tuple, and `mut` before it for every name.
`if let (name, args) = line.split_once(" ") { … }` takes the command and its arguments out of
the `(&str, &str)?` in one step. A pattern takes its parts by value; `&` and `&mut` name one
value, so `if let &(a, b)` is refused (`DZ0207`): refer to the whole, `if let &p = … { p.0 }`.
A pattern of the wrong shape for what is inside is `DZ0501`. `[DECIDED — T-0455, the user's
call, 2026-12-07]`

So `if let &mut p = ptr` is the checked pointer-to-reference conversion of §5.2. The binding
exists in the first block only, `else if` chains as for any `if`, and `if let` is an
expression when both blocks produce a value. It does not take a fallible call: its `else`
has no `Error` to hand over, so the failure would be dropped unseen, which §9.5 exists to
prevent — that is `or`'s job (`DZ0529`). `[DECIDED — §18.36, §18.61]`

An optional can also be tested without taking the value out: `m == none` and `m != none`,
through a reference to it too: `kept[i] != none` on a `List<Level?>`, whose `kept[i]` is a
reference to the optional, asks whether that element holds one (D-0141).
And **an optional equals a value of what it holds** when it holds that value: `wielded ==
slot`, for a `usize?` and a `usize`, is `false` when `wielded` is empty, and `!=` is its
opposite. That is for a payload compared as the machine does — a number, `bool`, `char`, an
enum or text; a struct's `Eq` is reached by taking the value out first, with `or`. Nothing
else compares a `T?`, and two optionals have no `==` (§18.36). `[DECIDED — D-0132]`

## 9.5 Propagation: `or return`

Bare `or return` means **propagate the failure**, and is legal only where the enclosing
signature can carry it:

| Left side | Enclosing signature | `or return` |
|---|---|---|
| `!->` call | `!->` | returns the `Error` ✅ |
| `!->` call | anything else | error[DZ0516] — the error has nowhere to go |
| `T?` | `-> U?` | returns `none` ✅ |
| `T?` | `-> void` | returns ✅ (nothing is discarded) |
| `^T` | `-> void` | returns ✅ |
| `^T` | `-> U?` | returns `none` ✅ |

```dz
pub fn load_level(path: &str) !-> Level {
    let file = File::open(path) or return
    let hdr  = file.read_header() or return

    if hdr.magic != LEVEL_MAGIC {
        return error(ErrorCode::BadMagic, "not a level file: {}", path)
    }

    let mut data = List<u8>::try_new(hdr.size) or return
    file.read_into(&mut data) or return

    return Level::parse(data)
}
```

Reserving bare `or return` for propagation is what keeps "I passed this up" and "I threw
this away" from sharing a spelling. A non-fallible function that wants to bail on failure
writes the discard out:

```dz
fn update_hud(&mut self) {
    let cfg = load_config() or { ignore; return }               // explicit drop
    let cfg = load_config() or { e -> log::debug("{}", e.message); return }   // better
}
```

Any clause that binds and uses the error is self-evidently deliberate, so neither form
warns. `[DECIDED — 18.8]`

A block clause given an `Error` that leaves by `return` and does neither drops the error
without saying so, and that **warns** (`DZ0912`). In a `!->` function it is the trap the
braces set: `f() or return` passes the error on, and `f() or { return }` returns success
with the error gone. A `T?` or a `^T` has no error to drop, and a fallback value, `or { 0 }`,
is not a `return`, so neither warns. `[DECIDED — D-0019]`

## 9.6 Fallback

The most common thing game code does with a failure is substitute something and keep
rendering, so that is the cheapest clause to write:

```dz
let tex = load_texture(path) or Textures::Missing
let cfg = load_config() or Config{}
let hp  = self.find_player(id) or return
```

A missing texture becomes the pink checkerboard, a missing config becomes the defaults, and
the frame keeps going.

## 9.7 Consumption

**A fallible call must be consumed in the statement in which it appears.** There is no `T!`
type, so there is nowhere for the value to go otherwise.

```dz
file.write(data)                        // error[DZ0510]: fallible call not consumed
file.write(data) or ignore              // ok — explicitly dropped
file.write(data) or return              // ok — propagated
let n = file.write(data) or 0           // ok — handled
f(g() or return)                        // ok — `or` is an expression
```

`T?` and `^T` are ordinary values and are not subject to this rule; they may be stored,
passed, and returned freely. The rule exists because a fallible call carries an `Error` that
someone has to look at. `[DECIDED]`

This replaces the v0.4 must-use rule. It is stricter — the old rule permitted a `!T` to sit
in a binding and be examined later — and that is the intended trade: a result that outlives
its statement is a design mistake in a language with no way to store one.

## 9.8 What is *not* an error: panics

Most things that go wrong in a game are not recoverable and should not be modelled as
errors. `panic!("...")` aborts with a message, a `SourceLocation`, and a stack trace in debug
builds. It formats as `println!` does (§12.9), but without allocating — the allocators
panic too — so a message longer than a few hundred bytes is cut.

The location is the `panic!`'s own line, unless a `SourceLocation` is passed as the **last
argument**, after the format arguments: `panic!("missing {}", what, loc)`. That is how a
helper reports its caller's line — it takes `loc: SourceLocation = #location` (§12.7) and
hands it on. A `SourceLocation` cannot be formatted, so it is never mistaken for a value.
`assert(cond, msg = "")` is the standard library's helper of this kind. `[DECIDED]`

Panics are for: out-of-bounds indexing, failed assertions,
exhausted fixed-size pools, and violated invariants. Running out of stack is one too, from a
recursion with no end or a frame too large: `panic: stack overflow`, on the main thread and
any `spawn` starts (§1.1). It has no location: what reports it runs on a stack of its own,
after the thread's has run out. Errors are for: I/O, parsing,
user-supplied data, and anything crossing a boundary you do not control.

**Allocation failure is a panic by default.** An allocator's `alloc` returns `^mut u8` and
panics on failure (§14);
`fn try_alloc(n: usize) !-> ^mut u8` covers the rare code (console memory budgets, streaming)
that genuinely handles OOM. Making every allocation fallible would put `or return` on every
line of `Buffer` for a case that, on a PC game, means the process is already dead.
`[PROPOSED]`

Panics compile to a call into the Dazzle runtime (§16.4), which ends the process; there is
no unwinding, so nothing a program calls needs exceptions.

## 9.9 Reserved: `collect`

`collect` is reserved as a fourth clause for accumulating failures rather than acting on
each one — batch validation, asset manifests, anything where you want every error rather
than the first:

```dz sketch
let mut errs: List<Error>
for path in manifest { load_asset(path) collect errs }
```

Nothing in this section forecloses it, because it is another eliminator rather than a new
type. Not in v0.5. `[OPEN — 18.18]`
