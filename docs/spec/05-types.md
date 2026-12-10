# 5. Types

## 5.1 Primitives

```
i8 i16 i32 i64        signed integers, two's complement
u8 u16 u32 u64        unsigned integers
isize usize           pointer-sized
f32 f64               IEEE-754
bool                  1 byte, values true / false
char                  32-bit Unicode scalar value
void                  the type of a function that returns nothing
```

Integer overflow **wraps, in every build**, and never panics: `+`, `-` and `*` on an `i32`
that goes past its range come back round, as they do in C, Java and C# — for signed types
too, where C++ would leave it undefined. A program that wants something else says so with
the methods on `Integer` (§14.4): `a.checked_add(b)` gives a `T?`, `a.saturating_sub(b)`
stops at the limit. `[DECIDED — §18.63]`

The rest of integer arithmetic is defined too, so no operator reaches what C++ leaves
undefined. Where an answer exists, it wraps; where none does, it panics, as an index out of
bounds does:

| Operation | Result |
|---|---|
| `a / 0`, `a % 0` | panics, naming the line; a divisor that is a constant zero is an error (`DZ0580`) |
| `MIN / -1` | `MIN`: the overflow wraps, as above |
| `MIN % -1` | `0` |
| `a << n`, `a >> n` | `n` is taken modulo the width, so `1 << 40` on an `i32` is `1 << 8`; a negative `n` is a large one |
| a negative value shifted left | wraps, as a multiplication by a power of two would |
| `>>` on a signed value | arithmetic: the sign is copied in |

A float divided by zero is an infinity or NaN, as IEEE 754 says. `[DECIDED — D-0094 point 5]`

There are no implicit numeric conversions, in either direction, ever — not even widening.
`let a: i64 = some_i32` is an error; write `some_i32 as i64`. Untyped *literals* are the
sole exception (§2.5). This is the single most common source of silent bugs in C++ game
code and it costs nothing to forbid. `[DECIDED]`

## 5.2 Pointers and references

Five ways to refer to something — the model your samples already use, plus `&mut` and
`^mut`.

| Syntax | Meaning | Nullable | Mutable | Owns |
|---|---|---|---|---|
| `&T` | shared reference | no | no | no |
| `&mut T` | exclusive reference | no | yes | no |
| `^T` | raw pointer, read-only | yes | no | no |
| `^mut T` | raw pointer | yes | yes | no |
| `own ^mut T` | owning pointer | yes | yes | **yes** |

- **`&T` / `&mut T`** are what you pass to functions. They are guaranteed non-null and
  **cannot be stored in a struct field**, cannot be heap-allocated, and cannot be `own`ed.
  A reference therefore only ever lives on the stack, so it cannot outlive its frame by
  being smuggled into a heap object. `[DECIDED — §18.3]` A `view struct` is the one
  exception D-0093 makes: it may hold views, a `&T` among them, and is itself placed as a
  reference is (§6.7). Its constructor binds a reference field in its opening statements;
  anywhere else, assigning to one writes through it.

  Non-null is enforced at the point of conversion, not by analysis. That the target is
  still alive is what ties check (§6.7).

  This is a cheap heuristic, not a proof. What the rule buys is that the most common
  dangling case costs zero analysis to prevent, that `&T` keeps a meaning stronger than
  "non-null pointer", and that ties (§6.7) — which check the rest, a reference into storage a
  call has moved — never have to appear on a struct.

  The practical consequence: a **context struct holds `^T`, not `&T`.**

  ```dz
  struct ButtonCtx {
      btn:        ^Button      // not &Button — this struct could be stored
      input:      ^Input
      delta_time: f32
  }
  ```
- **`^T`** and **`^mut T`** are C pointers — `const T*` and `T*`. Nullable, freely
  storable, no guarantees. This is how you build a scene graph with parent back-pointers,
  and it is on you to keep it valid. A `^T` is only read through; a `^mut T` may be written
  through as well. They stand to each other as `&T` and `&mut T` do, and as `&[]T` and
  `&mut []T` do: read-only unless `mut` is written. `[DECIDED — §18.37]`
- **`&T` is read-only all the way down.** Nothing reachable through a `&` is written: a
  `&mut` field of a view struct (§6.7) reached through `&` reads as a `&`, and a `^mut`
  field as a `^`, so a method taking `&self` cannot write through either, and a function
  taking `&T` writes nothing `T` reaches. An iterator that hands out `&mut` items takes
  `&mut self` to do it (`Iterate::get`, §10.4). Inside `unsafe` a `^mut` field may still be
  written, which the block vouches for, as `std`'s `Rc` writes its count. This is what lets
  two threads read through one `&` (§22.2); on one thread it makes a `&` mean what it says.
  `[DECIDED — D-0096]`
- **`own ^mut T`** is a `^mut T` that this struct is responsible for releasing. It changes
  the *type's* semantics — see §6. `own ^T` exists too, an owned block that is only read,
  but a container writes into what it owns, so `own ^mut T` is the usual form.

**Reading through a reference.** A `&T` or `&mut T` is accepted where a `T` is wanted, and
copies the value it refers to — `return m` in a function returning `Movie`, `let v: Vec3 =
r`, an argument, a field. Reading cannot fail, so it is not spelled out. Only plain data
can be read this way (§6.3): any other value would have to be moved, and nothing may be
moved out of a borrow (`DZ0402`, §6.4), so a copy of it is written `r.clone()`, and in a
generic body that means `T: Clone` (D-0106). Where no type is
wanted, a reference stays a reference: `let r2 = r` is another `&T`. `[DECIDED — §18.35]`

An operand of a comparison, an arithmetic or a bitwise operator is read the same way when
it refers to a number, `bool`, `char`, `&str` or an enum: `x > 2`, `x * 2` and `x & 1` on a
`&i32` work on the `i32`, whether or not a type is wanted of the result, so a predicate
taking `&T` reads as one taking `T`. So is a bound of a range: `0..counts[0]`, where
`counts[0]` is a `List<i64>`'s `&i64`, runs to the number (D-0132). A reference to a struct is
compared through `Eq` and `Ord` as before (§11.2).

A comparison only reads, so a writable reference or pointer compares with a read-only one
to the same type: a `&mut String` with a `&String`, either way round, and a `^mut T` with a
`^T`. That is what makes `xs[i] == name` work on a `let mut` list, whose `xs[i]` is
`index_mut`'s `&mut T` (§11.2). The types must still be the same once writability is set
aside: `&mut String` and `&str` do not compare.

**There is no reference to a reference.** `&r` or `&mut r` on an `r: &mut T` refers to the
`T` that `r` refers to, and is a `&T` or a `&mut T`; so is `&mut list[i]`, whose `IndexMut`
already hands back a reference (§11.2). `&mut` of a `&T` is an error, since nothing writable
is behind it.

**Writing through a reference.** Assigning to a `&mut T` writes the `T` it refers to — `x = 1` and `x += 1` on an `x: &mut i32` change the caller's integer — since a reference cannot be pointed elsewhere. Through a `&T` that is an error. `[DECIDED — §18.44]`

**Converting between them.** Forming a pointer changes nothing, so a reference becomes a
pointer of the same writability for free — `&T` → `^T`, `&mut T` → `^mut T` — and anything
writable also serves where the read-only form is wanted (`&mut T` → `^T`, `^mut T` → `^T`).
Nothing converts the other way: a `&T` or a `^T` never becomes a `^mut T`, which would gain
the right to write. Behind a `^mut` the pointee must match exactly, so a `^mut ^mut T` is not
a `^mut ^T` — through it, a read-only pointer could be stored where a writable one is
expected, which is why C forbids `T**` → `const T**` too. A pointer becomes a reference
through an `or` clause like any other fallible thing (§9.4), because a pointer may be null
and a reference may not:

```dz
let btn = unsafe { ctx.btn or return }                  // propagate
let btn = unsafe { ctx.btn or panic!("button missing") } // assert, with a message
let btn = unsafe { ctx.btn or unreachable }             // checked in debug, free in release
draw(ctx.btn)                                   // error[DZ0522]: expected &Button, found ^Button
```

`ctx.btn` is a field with no tie, so each conversion is in `unsafe`; a tied pointer, as
below, converts without one.

The reference it produces is as writable as the pointer: a `^mut T` gives a `&mut T`, and a
`^T` gives a `&T`. Non-null is the only guarantee a reference carries that a pointer does
not, so it is worth one line at the boundary. The check happens once, where the pointer
enters scope, rather than on every function entry downstream. `[DECIDED — §18.16, §18.37]`

**Using a pointer is `unsafe`.** Nothing can check that a `^T` still points at something, so
the operations that assume it does are allowed only inside an `unsafe` block, or in the body
of an `unsafe fn`. Dereference is postfix `^`, and `.` reaches through a pointer on its own —
both count:

```dz
let p: ^mut Player = &mut world.players[0]   // forming a pointer: safe
if p != null { ... }                         // comparing, copying, storing, passing: safe
let pl = p or return                         // the checked conversion: safe
pl.health -= 10                              // through the reference: safe

unsafe {
    p.health -= 10                           // `.` through a `^mut T`
    let h = p^                               // explicit deref, copies the Player
}
```

Unsafe, and only these: `p^`, `.` and `[i]` through a `^T`, a pointer cast (§10.6),
`construct`, `destroy`, `move_out`, `memcpy` and `memmove` (§14.3), and calling an `unsafe
fn`. Everything else stays safe — forming, copying, storing, comparing and passing pointers,
and the `or` conversion of a **tied** pointer, whose null check is the one thing that *can*
be checked.

**An untied pointer becomes a reference only in `unsafe`** (D-0093 point 11, T-0114). A
pointer is tied when it was made from a place, as `p` above is, or a safe call returned it
under a tie, `in` or elided — `xs.first() or return` stays safe, since the callee's body is
held to that tie. A pointer parameter, a pointer field with no tie, a cast and C's pointers
are untied: `ctx.btn or return` is `DZ0418`, and `unsafe { ctx.btn or return }` is the
programmer's word for it. `if let &b = ctx.btn` is the same conversion, in every binding
form, and `if let &b = unsafe { ctx.btn }` vouches for it. So a context struct's `^mut World` needs `unsafe` to use, which is
honest: that aliasing is what §6.7 cannot check. A function may not hand an untied pointer
out under a tie it cannot back, `return ctx.world` from `-> ^mut World in ctx` (`DZ0419`);
`return unsafe { ctx.world }` vouches for it. With this, everything unchecked is written
`unsafe`.

An `unsafe fn` is one whose callers must uphold something the compiler cannot see; its body
is an `unsafe` block, and calling it needs one:

```dz sketch
unsafe fn poke(p: ^mut i32, v: i32) { p^ = v }

unsafe { poke(slot, 3) }
```

`unsafe` marks raw memory; it is not a proof. What happens inside it is vouched for rather
than checked, so a mistake there can break the promise that safe code has no undefined
behaviour (§1.1). It relaxes no other rule: moving out of `p^` is still `DZ0402` inside
`unsafe`. What it buys is that every
place a dangling pointer can bite is marked, and that a container's raw-memory work sits
behind the safe interface it offers. Pointers are the escape hatch, not the everyday tool:
shared ownership is the standard library's `Rc<T>`, sole ownership of a heap value `Box<T>`, and
a reference that notices its target is gone `Weak<T>` (§14.5). `[DECIDED — §18.16]`

`null` is a value of every pointer type, `^T` and `^mut T` alike. There is no null `&T`.

**Auto-referencing.** Method receivers are auto-referenced: `buf.resize(8)` works and
passes `&mut buf` when `resize` takes `&mut self`. Free functions are **not** auto-referenced —
you write `resize(&mut buf, 8)` — so that reading a call site tells you whether the callee
can modify the argument. `[PROPOSED]`

## 5.3 Arrays, slices, and strings

```dz sketch
[8]f32          fixed-size array; a value type, copied on assignment
&[]f32          slice: { ptr: ^f32, len: usize }; a read-only view, never owns
&mut []f32      the same view, through which elements may be written
const &[]f32    a slice of elements in static storage, such as reflection's tables
(&[]f32)?       a slice that may be absent: the same view, or `none`
[N]T            N may be any compile-time constant expression
```

**A slice is borrowed** (D-0093, T-0110): it views elements something else owns, so it is
written as a reference and lives only where one does, as text does (`DZ0517` in a field or
a plain type argument, outside a `view struct`; a `List<&[]T>` is a view itself, §6.7). A bare `[]T`, `[]mut T`, `const
[]T` and `&[]mut T` are `DZ0577`, which `dz fix` respells. A `const &[]T` is no view and may
be stored; for now only the compiler makes one, for reflection's tables.

**A slice carries its own writability, exactly as a reference does.** `&[]T` and `&mut []T`
stand to each other as `&T` and `&mut T` do (§5.2): the elements of a `&[]T` cannot be
assigned or `&mut`-borrowed no matter how the slice itself is bound, and a `&mut []T`
satisfies a `&[]T` parameter while the reverse is rejected. Both are two words wide and
identical at runtime; the distinction is entirely in the type.

The alternative — one `[]T` whose writability follows the binding that holds it — was
rejected because a slice is a *view*, so the binding says nothing about the elements: a
`fn fill(dst: &[]f32)` could then never be written, and there would be no spelling for
"you may read these and not write them", which is the whole reason `&`/`&mut` exists.
`[DECIDED — §18.22]`

**Indexing an array or slice is bounds-checked in every build**, release included: it is
safe code, and an out-of-range `buf[i]` panics with the file, line, index and length rather
than reading past the end. A loop over `0..xs.len` pays nothing for it, since the optimiser
proves the check redundant. Where it does cost, the unchecked read is spelled out: `xs.ptr` is
the first element as a pointer, and indexing that is pointer arithmetic, inside `unsafe`.
`.ptr` is as writable as its view: a `[]mut T` or a writable array gives a `^mut T`, and a
`[]T` or a read-only array a `^T` (§5.2). `[DECIDED — §18.37]`

**Indexing a `^T` is pointer arithmetic**, as in C: `p[i]` is the `i`th `T` after `p`, and
it is never checked, because a pointer carries no length to check against — which is why it
is `unsafe` (§5.2). This is what a container's `m_data[i]` over its `own ^mut T` is (§8.3). A
`^T` is not a sequence, so `for x in p` remains an error — make a slice when you want one.

**An array literal** is a bracketed list, and its type is an array of exactly as many
elements as it lists:

```dz
let a = [1, 2, 3]                  // [3]i32 — the length comes from the literal
let b: [4]f32 = [1, 2, 3, 4]       // the elements take the annotation's element type
let grid = [[1, 2], [3, 4]]        // [2][2]i32
let empty: [0]i32 = []
```

Three rules, each of which exists to keep the literal readable rather than clever:

- **The length is exactly what is written.** `let a: [8]i32 = [1, 2]` is an error naming
  both lengths. "The rest is zero" is already spelled `let mut a: [8]i32`, since §6.2
  initialises every value — so a short literal would be a second way to say something the
  language already says, at the price of the length living only in the annotation.
- **There is no repeat form.** A zeroed array is `let mut a: [1024]f32` and needs no syntax;
  a non-zero fill is a loop or the stdlib's `fill`. A `[0; 8]` spelling is in any case not
  available: §2.2 makes `;` a terminator and suppresses terminators after `[`, so it could
  not be told apart from a line break inside the literal.
- **A literal may not be stored as a slice.** `let s: &[]i32 = [1, 2, 3]` is rejected: the
  array is a temporary, so the slice would point at storage that is already gone. Passing
  one is fine — `f([1, 2, 3])` on an `fn f(xs: &[]i32)` — because the temporary outlives the
  call. This is not lifetime analysis; it is one rule about one certain mistake.

The element type comes from the annotation when there is one, so `[4]f32 = [1, 2, 3, 4]`
gives four `f32`s rather than four `i32`s converted (there are no implicit conversions —
§5.1). With no annotation the elements must agree, and an untyped literal defaults as §2.5
says. `[DECIDED — §18.24]`

```dz sketch
&str            UTF-8 text borrowed from what owns it: { ptr: ^u8, byte_len: usize }. Never
                owns. Not null-terminated. Immutable.
const &str      text whose bytes are in static storage: a literal's, a constant's.
(&str)?         text that may be absent: the same { ptr, byte_len }, or `none`.
String          stdlib: owning, growable. Written in Dazzle, not builtin.
&cstr           a null-terminated C string borrowed from what owns it, for C interop.
const &cstr     a literal's C string, in static storage.
^cstr           C's own pointer to a C string: untied, and it may be null.
```

**Text is borrowed** (D-0093): it points into memory a `String` or a literal owns, so it
is written as a reference, `&str`, and lives only where a reference does — a local, a
parameter, a result — never in a field or a plain type argument (`DZ0517`), except inside a
`view struct` (§6.7). A container with a `view` parameter takes it, `List<&str>`, and is
then a view itself (§6.7, D-0136). A bare `str`, `str?` or `^str` for `(&str)?`, `const str`
for `const &str` and `&mut str` are `DZ0575`, which `dz fix` respells. Text to keep is a
`String`, or `const &str` when it is static. Text that may be absent, `(&str)?`, is an
optional like any other: empty when it is `none`, and `or` gives the `&str` back. A `String` passed where a `&str` is wanted is its text, borrowed for the call (§7.2).
An implementation for text is written for `&str`: `impl Format for &str`.

**A slice of part of a sequence** is written with a range: `xs[a..b]`, `xs[a..]`, `xs[..b]`,
on an array, a slice, or a type that implements `Slice` (§11.2), which `List` does. Both
ends are checked when it runs, as an index is: an end past the length, or `a > b`, panics at
the line that cut. On a pointer it is `unsafe` and unchecked, and the end must be written,
since a pointer carries no length. The slice is as writable as what it views — a `[]mut T`, a
`^mut T`, or an array or `List` that may be written gives a `[]mut T`.
`[DECIDED — §18.50, D-0100]`

**Each has a way that does not panic.** `xs.get(i)` is a `(&T)?` and `xs.slice(a, b)` a
`(&[]T)?`, `none` exactly where `xs[i]` and `xs[a..b]` would panic; `get_mut` and `slice_mut` give
writable ones. `xs[a..b]` is for a range the program computed and knows is valid; `slice` is
for one that comes from input, where failure is a case to handle: `let part = xs.slice(a, b)
or return`. An array has its slice's, a writable slice a read-only one's too.
`[DECIDED — D-0100]`

**A slice answers `len()` and `is_empty()`** as a `List` does, beside its `len` field, so
"how many" has one spelling on every collection: `world.actors.values().len()`.
`[DECIDED — D-0134]`

**Text says its unit.** UTF-8 text is reached by byte or by character, and a position means
nothing without saying which, so text has no brackets (`DZ0515`) and every way in names its
unit, panicking where its `get_` or `slice_` twin gives `none`:

| | panics | `none` instead |
|---|---|---|
| one byte, `u8` | `s.byte(i)` | `s.get_byte(i)` |
| bytes `a..b`, as text | `s.cut_bytes(a, b)` | `s.slice_bytes(a, b)` |
| character `n`, `char` | `s.char(n)` | `s.get_char(n)` |
| characters `a..b`, as text | `s.cut_chars(a, b)` | `s.slice_chars(a, b)` |

`s.byte_len` is the length in bytes, and `s.len()` in characters (`s.len` is `DZ0586`). By
bytes is a step: positions from `find` and `split` are bytes, and a cut by bytes also panics,
or gives `none`, when an end falls inside a character, so a piece is always text. By
characters the text is read from the start, so it costs time in proportion to the position,
which is why it is a method and never `s[i]`. `[DECIDED — D-0100]`

**A `&str` is `{ ptr, byte_len }`**, and `s.byte_len` and `s.ptr` read them. Its bytes are
`s as []u8`. The way back is `str::from_utf8(bytes)`, a `(&str)?` that is `none` when the bytes are
not well-formed UTF-8; `bytes as &str` skips the check and is `unsafe`, as is `p as &cstr`
for a `^u8`. `[DECIDED — §18.50]`

**A C string is borrowed too** (D-0093, T-0112), in three forms that are all a `const char*`
to C++: `&cstr` views what owns it, a `String` say, and is tied to it as any reference is,
so it is a view (`DZ0517` in a field); `const &cstr` is a literal's, which never dies and
may be stored; `^cstr` is C's own pointer, untied and possibly null — what a C function
returns, and what a C `const char*` parameter takes, from any of the three. `or` turns a
`^cstr` into a `&cstr`, and `null` empties one. A bare `cstr`, `const cstr`, `&mut cstr`
and `^mut cstr` are `DZ0578`, which `dz fix` respells.

String literals live in static storage, with a zero after the last byte. **A string literal
is a C string wherever one is wanted** — a parameter, an annotated `let`, a field — and
costs nothing: C++ sees the literal itself, so `rl::InitWindow(1280, 720, "Dazzle")` is the
call it looks like. `"x" as &cstr` says the same explicitly. The other way, `c as &str`
measures a C string and copies nothing; measuring C's `^cstr` is `unsafe`, since C owns
what it points at and it may be null. A runtime `&str` cannot become a `&cstr`: nothing
follows its last byte, so a C string needs a copy, and a copy has to be owned and freed. That
owning C string is a `String`, which keeps a zero after its bytes and frees them when dropped:
`String(name)` copies, and its `as_cstr()` borrows the copy as a `&cstr` (§14.4); a
`String` passed as an argument where a C string is wanted is borrowed that way on its own
(§7.2). `s.as_str()` borrows the text. `[DECIDED — §18.39, D-0081, D-0089]`

**A `const &str` is text that never dies**: its bytes are in static storage, a literal's or
a constant's. The constness is the reference's, since what it points at never dies. It is
the same `{ ptr, byte_len }` as a `&str` and the same C++ type, and reads as a `&str` wherever
a `const &str` is not wanted — a call, a comparison, `{}`, `.byte_len` — so every implementation
for `&str` is one for `const &str`. A `&str` never becomes a `const &str`, since it may view
a `String`. **A string literal is a `const &str` wherever one is wanted**, as it is a
`const &cstr`; elsewhere it is a `&str`, so `let mut label = "none"` can later take any text, while
a `let` with no type keeps a `const &str` value's type. Because nothing kills it, a `const
&str` carries no tie (§6.7) and is no view: it can be returned from anything, held in a
field and put in a container, `List<const &str>`, where a `&str` may not.

```dz
pub fn name(&self) -> const &str {
    switch self {
        case Idle { return "idle" }
        case Walking { return "walking" }
    }
}
pub struct Enemy { pub kind: const &str }
let was = enemy.state.name()
enemy.state = State::Idle{}         // `was` is still valid: it points into nothing that dies
```

Only `&str` may follow `const`: `const i32` is `DZ0569`. `[DECIDED — D-0092, D-0093]`

Because `?` binds to the type name, `&[]T?` is a slice **of optionals**. A slice that may
be absent is `(&[]T)?`, a reference or nothing, as text that may be absent is `(&str)?`
(D-0093, T-0110, T-0323).

## 5.4 Compound types

```dz sketch
(i32, f32)              tuple
T?                      optional  — see §5.6; built in, not a library type
fn(i32, f32) -> bool    function pointer
fn(&str) !-> i32        a function that may fail (§8.1, §9)
view fn(i32) -> bool    a closure, or a function, of that signature (§7.8)
```

Tuples exist mainly for multiple return values; they have positional access `t.0`, `t.1`
and destructuring `let (x, y) = point()`, nested as deep as the tuple is,
`let ((x, y), z) = …`, and in an `if let` the same way (§9.4). `[PROPOSED]` A tuple is also what a pack is kept in,
`(..T)`, and `..t` spreads one into a call's arguments or another tuple, `(..t, 3)` (§8.7).
A tuple may have any number of elements.

Parentheses around one type group it: `(fn(i32) -> bool)?` is an optional function, as
`(&T)?` is an optional reference, since a `?` after a function type belongs to its result
(§20). `[DECIDED — D-0160]`

## 5.5 Compile-time type queries

Every type answers a set of queries via `::`, evaluated during checking and usable in `if`
conditions that the compiler then folds away:

```dz sketch
T::size                    usize, like sizeof(T)
T::align                   usize
T::name                    str, the source-level name
T::is_trivially_copyable   bool — no drop, no copy, all fields trivially copyable
T::is_relocatable          bool — a move may copy the bytes and forget the source (§14.3)
T::is_copyable             bool — has an implicit or explicit copy
T::has_drop                bool
T::fields                  a compile-time sequence of the fields — deferred (§12.11, §13.4)
```

`sizeof(T)` and `alignof(T)` are accepted as aliases for `T::size` / `T::align`, because
they read better in allocation code, which is where they almost always appear.

Dazzle has no layout model of its own: `T::size` and `T::align` are what the target's C++
compiler says, for a struct laid out as §7.3 describes.

## 5.6 Modality

The type sigils divide on two axes, and keeping them apart is what stops them composing
into unreadable stacks.

| Axis | Spelled | Asks |
|---|---|---|
| **Access** | `^T` `^mut T` `&T` `&mut T` `own ^mut T` `&[]T` `&mut []T` | how do I reach this value? |
| **Responsibility** | `own` | who frees it? |
| **Modality** | `T?` | is the value there at all? |

Access is prefix, modality is postfix, and they never compete for the same position:

```dz sketch
T?              an optional T
(&T)?           a reference or nothing: what a lookup hands back
^T              C's pointer, which may be null
^T?             a pointer to an optional T
&T?             a reference to an optional T; dereferences to T?
[]T?            a slice of optionals
own ^T?         an owning pointer to an optional T
```

**A reference or nothing is `(&T)?`** (`(&mut T)?`), an optional like any other: empty when it
is `none`, taken apart with `or` and `if let`, compared with `none`. It is what a safe lookup
hands back, tied as the reference is: `xs.get(i)`, `map.get(&k)`, `xs.first()` are
`(&T)? in self@items`. `if let &v = xs.get(i)` and `if let v = xs.get(i)` both bind the
`&T` it holds, and `&mut v` the `&mut T` of a `(&mut T)?`. Only safe code makes one, so turning
it back into a reference needs no `unsafe`. `^T` is C's pointer, read only in `unsafe` or
turned into a reference where its tie is known; `null` is its empty case, and comparing a
`(&T)?` with `null`, or returning `null` for one, is an error whose fix writes `none`. A
generic result `T::Item?` whose instance is a reference is the same `(&T)?`. `(^T)?` is not a
type: a pointer already says it may be absent. `[DECIDED — D-0138]`

Text that may be absent is `(&str)?`, and a slice that may be absent `(&[]T)?`: views that
may be absent are references or nothing too (§5.3). `^str` and `^[]T`, their spellings until
r179, are `DZ0575` and `DZ0577`, which `dz fix` respells.

**A `Nullable` type has no optional either.** A type implementing `Nullable` (§14.5) — `Box`,
`Rc`, `Weak`, or one of a program's own — already says that it may hold nothing, which is
what lets `== null`, `if let` and `or` use it as it is. So `T?` written over one, or over a
parameter bounded by `Nullable`, is `DZ0907`: write `T`. Only what is written is refused. A
generic's own `T?` given such a type stays an optional, as for every other instance, so that
a `List<Box<Node>>`'s `pop` still tells an empty list from a popped `null`; `pop() or null`
is the box. `[DECIDED — D-0127]`

Fallibility is not on this table because it is not a property of a value. See §9.
