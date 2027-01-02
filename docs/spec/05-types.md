# 5. Types

## 5.1 Primitives

The built-in scalar types:

```
i8 i16 i32 i64        signed integers, two's complement
u8 u16 u32 u64        unsigned integers
isize usize           pointer-sized
f32 f64               IEEE-754
bool                  1 byte, values true / false
char                  32-bit Unicode scalar value
void                  the type of a function that returns nothing
```

**Every integer type names its limits**: `i32::MAX` and `i32::MIN` are the largest and the
smallest value of an `i32`, and so for each of the ten. Each is a constant of its own type, used
where a constant is wanted: another constant, an array's length, a `case`. `usize`'s and
`isize`'s are the target's. A float has neither, and nor does a type parameter, `T::MAX`.
(D-0230)

```dz
const HIGHEST: u8 = u8::MAX

on start() {
    let mut nearest = i32::MAX
    for d in [40, 7, 12] {
        nearest = nearest.min(d)
    }
    println!("{} {} {}", nearest, HIGHEST, i64::MIN)   // 7 255 -9223372036854775808
}
```

**A sum that does not fit its type stops the program in a debug build, and wraps in a release
one.** `+`, `-`, `*` and a unary `-` on an integer, and `MIN / -1`, are held to the type's range by
every build that is not `--release` or `--shipping`, whatever makes it: the program panics, as at an
index out of bounds, saying both numbers and the line. A release build comes back round, for signed
types as well as unsigned ones, since a test on every sum costs a loop of them too much. No sum is
undefined in either, as signed overflow is in C, and since an index is checked in both (§5.3) a sum
that went wrong never reaches outside a list. (D-0063)

```dz
struct Player {
    pub hp: u8 = 20

    pub fn take_damage(&mut self, amount: u8) {
        hp -= amount        // debug: panic: 20 - 25 does not fit in `u8`. Release: 251
    }

    pub fn take_damage_to_zero(&mut self, amount: u8) {
        hp = hp.saturating_sub(amount)    // 0, in both
    }
}
```

The methods of `Integer` (§14.4) say what should happen instead, the same in every build:
`a.checked_add(b)` gives a `T?`, `a.saturating_sub(b)` stops at the limit, and `a.wrapping_mul(b)`
comes round, as a hash or a random generator means to.

**`[build] check_overflow = true`** (§3.1) makes a release build stop too. Said by the program's own
manifest it holds for the whole program, its dependencies and `std` in it. Said by a dependency's, it
holds for the code written in that module: in its functions, in its generic ones for whatever type
they are made, and in its closures and defaults; what a macro of its makes is the code of the module
that invokes it. `false` is what a manifest without the line says, and turns nothing off: not in a
debug build, nor what the program asks for.

**A sum of constants that does not fit is an error** (`DZ0942`), in every build: `255 + 1` in a `u8`,
and `FULL + 1` after `const FULL: u8 = 255`. One that is meant says so, `FULL.wrapping_add(1)`, which
is a constant as the sum is.

The rest of integer arithmetic is defined too, so no operator has undefined behaviour:

| Operation | Result |
|---|---|
| `a / 0`, `a % 0` | panics, naming the line; a divisor that is a constant zero is an error (`DZ0580`) |
| `MIN / -1` | does not fit, as `-MIN` does not: a debug build panics, and a release one gives `MIN` |
| `MIN % -1` | `0` |
| `a << n`, `a >> n` | `n` is taken modulo the width, so `1 << 40` on an `i32` is `1 << 8`; a negative `n` is a large one. A constant that is not one of the width's places is a warning (`DZ0930`) |
| a negative value shifted left | wraps, as a multiplication by a power of two would |
| `>>` on a signed value | arithmetic: the sign is copied in |

A float divided by zero is an infinity or NaN, as IEEE 754 says. (D-0094 point 5)

**The same float arithmetic gives the same bits everywhere**: with every C compiler, on every
processor, and in a debug and a release build. `+`, `-`, `*`, `/`, `%`, `sqrt` and what rounds to a
whole number each give the exact answer rounded once to the type they work in, and nothing joins or
reorders two of them: `a * b + c` rounds twice, though ARM and newer x86 processors have an
instruction that rounds once. So a game saved as a seed and its inputs plays back the same on
another machine. `sin`, `exp`, `pow` and their like are not promised: they are the system's C
library's, whose last bits differ. (D-0225)

`%` on floats is the remainder of a division truncated toward zero, as on integers, C's
`fmod` and Rust's `%`: the result has the sign of the dividend, so `-1.5 % 1.0` is `-0.5`
and `7.5 % -2.0` is `1.5`. A divisor of zero gives NaN, as does an infinite dividend; an
infinite divisor gives the dividend. A value wrapped into `[0, m)`, a time or an angle,
is `((x % m) + m) % m`.

```dz
on start() {
    let t: f32 = 9.5
    println!("{}", t % 4.0)      // 1.5
    println!("{}", -1.5 % 1.0)   // -0.5
}
```

**There are no implicit numeric conversions**, in either direction, not even widening. `let
a: i64 = some_i32` is an error (`DZ0501`); write `some_i32 as i64`. Untyped literals are the
only exception (§2.5). A silent conversion is one of the most common sources of bugs in C and
C++ game code, and forbidding it costs nothing.

## 5.2 Pointers and references

Dazzle has five ways to refer to a value: two references, two raw pointers and an owning
pointer. They differ in whether they may be null, whether they may write, and whether they
own what they point at.

| Syntax | Meaning | Nullable | Mutable | Owns |
|---|---|---|---|---|
| `&T` | shared reference | no | no | no |
| `&mut T` | exclusive reference | no | yes | no |
| `^T` | raw pointer, read-only | yes | no | no |
| `^mut T` | raw pointer | yes | yes | no |
| `own ^mut T` | owning pointer | yes | yes | **yes** |

### References: `&T` and `&mut T`

A reference is what a function takes. It is never null. **A reference cannot be stored in a
struct field**, cannot be heap-allocated, and cannot be `own`ed (`DZ0517`). So a reference
lives only on the stack, in a local, a parameter or a result, and cannot outlive its frame by
being smuggled into a heap object. (D-0003)

A `view struct` is the one exception, which D-0093 makes: it may hold views, a `&T` among
them, and is itself placed as a reference is (§6.7). Its constructor binds a reference field
in its opening statements; anywhere else, assigning to such a field writes through it.

Non-null is enforced where a pointer becomes a reference, not by analysis. That the target is
still alive is what ties check (§6.7).

Why: the rule is a cheap heuristic, not a proof. It prevents the most common dangling
reference at no cost in analysis. It keeps `&T` meaning more than "a pointer that is not
null". And ties (§6.7), which check the rest, such as a reference into storage that a call
has moved, never have to appear on a struct.

In practice, **a context struct holds `^T`, not `&T`:**

```dz
struct ButtonCtx {
    btn:        ^Button      // not &Button: this struct could be stored
    input:      ^Input
    delta_time: f32
}
```

**`&T` is read-only all the way down.** Nothing reachable through a `&` is written. A `&mut`
field of a view struct (§6.7) reached through a `&` reads as a `&`, and a `^mut` field as a
`^`. So a method taking `&self` cannot write through either, and a function taking `&T`
writes nothing that `T` reaches. An iterator that hands out `&mut` items takes `&mut self` to
do it (`Iterate::get`, §10.4). Inside `unsafe`, a `^mut` field may still be written, which the
block vouches for; this is how `std`'s `Rc` writes its count. The rule is what lets two
threads read through one `&` (§22.2), and on one thread it makes a `&` mean what it says. (D-0096)

### Raw pointers: `^T` and `^mut T`

`^T` and `^mut T` are C's pointers, `const T*` and `T*`. They may be null, may be stored
anywhere, and carry no guarantees. They are how a scene graph with parent back-pointers is
built, and keeping them valid is the programmer's job. A `^T` is only read through; a `^mut
T` may be written through as well (writing through a `^T` is `DZ0507`). They stand to each
other as `&T` and `&mut T` do, and as `&[]T` and `&mut []T` do: read-only unless `mut` is
written. (D-0037)

`null` is a value of every pointer type, `^T` and `^mut T` alike. There is no null `&T`.

### Owning pointers: `own ^mut T`

`own ^mut T` is a `^mut T` that the struct holding it is responsible for releasing. It
changes the semantics of the *type* that holds it; see §6. `own ^T` exists too, an owned
block that is only read, but a container writes into what it owns, so `own ^mut T` is the
usual form.

### Reading and writing through a reference

**Reading through a reference.** A `&T` or `&mut T` is accepted where a `T` is wanted, and
copies the value it refers to: `return m` in a function returning `Movie`, `let v: Vec3 = r`,
an argument, a field. Reading cannot fail, so it is not spelled out. Only plain data can be
read this way (§6.3). Any other value would have to be moved, and nothing may be moved out of
a borrow (`DZ0402`, §6.4); a copy of it is written `r.clone()`, which in a generic body needs
`T: Clone` (D-0106). Where no type is wanted, a reference stays a reference: `let r2 = r` is
another `&T`. (D-0035) So `let start = i`, with `i: &mut usize`, reads the new value after
`i += 1`; when such a binding is read after a write through the reference it came from, the
compiler warns (DZ0927), since a value saved before changing it was meant as it was: `let
start: usize = i` copies it, and `let start: &mut usize = i` says the reference is meant.

```dz
struct Movie { pub id: i32 }

fn copy_of(m: &Movie) -> Movie {
    return m                        // copies the Movie
}

on start() {
    let m = Movie{ id: 1 }
    println!("{}", copy_of(&m).id)
}
```

An operand of a comparison, arithmetic or bitwise operator is read the same way when it
refers to a number, a `bool`, a `char`, a `&str` or an enum. `x > 2`, `x * 2` and `x & 1` on
a `&i32` work on the `i32`, whether or not a type is wanted of the result, so a predicate
taking `&T` reads as one taking `T`. So is the operand of `-`, `!` and `~`. A bound of a range is read the same way: `0..counts[0]`,
where `counts[0]` is a `List<i64>`'s `&i64`, runs to the number (D-0132). So is the index of an array,
a slice or a pointer: `xs[i]` in `for i in &order`. A reference to a
struct is compared through `Eq` and `Ord` (§11.2).

A comparison only reads, so a writable reference or pointer compares with a read-only one to
the same type: a `&mut String` with a `&String`, either way round, and a `^mut T` with a `^T`.
That is what makes `xs[i] == name` work on a `let mut` list, whose `xs[i]` is `index_mut`'s
`&mut T` (§11.2). The types must still be the same once writability is set aside: `&mut
String` and `&str` do not compare (`DZ0514`).

**There is no reference to a reference.** `&r` or `&mut r` on an `r: &mut T` refers to the
`T` that `r` refers to, and is a `&T` or a `&mut T`. So is `&mut list[i]`, whose `IndexMut`
already hands back a reference (§11.2). `&mut` of a `&T` is an error (`DZ0507`), since nothing
writable is behind it.

**Writing through a reference.** Assigning to a `&mut T` writes the `T` it refers to, since a
reference cannot be pointed elsewhere: `x = 1` and `x += 1` on an `x: &mut i32` change the
caller's integer. Through a `&T` that is an error (`DZ0507`). (D-0044)

**An element that is a `&T` is replaced.** In a `mut` array, list or tuple of references,
`h[0] = &b` and `t.0 = &b` point the element at `b`, as they do for a `&str`, and `for &mut r in
h { r = &b }` does it for each. What the element referred to is not written: `h[0] = 5` and
`h[0].x = 5` are errors, whatever `mut` thing holds the `&T`. The element is then tied to what
it refers to (§6.7).

### Converting between them

**A reference becomes a pointer for free.** Forming a pointer changes nothing, so a reference
becomes a pointer of the same writability, `&T` → `^T` and `&mut T` → `^mut T`. Anything
writable also serves where the read-only form is wanted: `&mut T` → `^T`, `^mut T` → `^T`.

Nothing converts the other way: a `&T` or a `^T` never becomes a `^mut T`, which would gain
the right to write (`DZ0501`). Behind a `^mut`, the pointee must match exactly, so a `^mut
^mut T` is not a `^mut ^T`. Through it, a read-only pointer could be stored where a writable
one is expected, which is why C forbids `T**` → `const T**` too.

**What is referred to is not converted.** A value may be made into another where it is wanted, as an
`i32` is into an `i32?` (§9.1), a function into a `view fn` (§7.8) or an array into a slice (§5.3). That is a new value, and
a reference, a pointer or a slice is to the one there is: a `&i32` is no `&i32?`, a `&[]i32` no `&[]i32?`, and a
`fn() -> i32` no `fn() -> i32?`, for whoever calls it reads what it gives. The value is made first, and referred to
(`DZ0501`, T-1509):

```dz error=DZ0501
fn show(n: &i32?) { println!("{}", n or 0) }

on start() {
    let n = 7
    let made: i32? = n
    show(&made)
    show(&n)        // error[DZ0501]: expected &i32?, found &i32
}
```

**A pointer becomes a reference through an `or` clause**, like anything else that may fail
(§9.4), because a pointer may be null and a reference may not. Passing the pointer where the
reference is wanted is an error (`DZ0522`):

```dz
struct Button { pub label: const &str }
struct ButtonCtx { pub btn: ^Button }

fn draw(b: &Button) { println!("{}", b.label) }

fn press(ctx: &ButtonCtx) {
    let a = unsafe { ctx.btn or return }                    // propagate
    let b = unsafe { ctx.btn or panic!("button missing") }  // assert, with a message
    let c = unsafe { ctx.btn or unreachable }               // checked in debug, free in release
    draw(a)
    draw(b)
    draw(c)
}

on start() {
    let ok = Button{ label: "ok" }
    press(&ButtonCtx{ btn: &ok })
}
```

```dz error=DZ0522
struct Button { pub label: const &str }
struct ButtonCtx { pub btn: ^Button }

fn draw(b: &Button) { println!("{}", b.label) }

on start() {
    let ok = Button{ label: "ok" }
    let ctx = ButtonCtx{ btn: &ok }
    draw(ctx.btn)       // error[DZ0522]: expected &Button, found ^Button
}
```

`ctx.btn` is a field with no tie, so each conversion above is in `unsafe` (see below). A tied
pointer converts without one.

The reference it produces is as writable as the pointer: a `^mut T` gives a `&mut T`, and a
`^T` gives a `&T`. Non-null is the only guarantee a reference carries that a pointer does
not, so it is worth one line at the boundary. The check happens once, where the pointer
enters scope, rather than on every function entry downstream. (D-0016, D-0037)

### `unsafe`

**Using a pointer is `unsafe`.** Nothing can check that a `^T` still points at something, so
the operations that assume it does are allowed only inside an `unsafe` block (`DZ0528`
elsewhere). Dereference is postfix `^`, and `.` reaches through a
pointer on its own; both count:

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

These, and only these, are unsafe: `p^`, `.` and `[i]` through a `^T`, and a `for` over what
one points at; a pointer cast
(§10.6); `construct`, `destroy`, `move_out`, `memcpy` and `memmove` (§14.3); calling an
`unsafe fn`, or through a value of an `unsafe fn(…)` type, which a function pointer from C has
(§5.4); and turning an untied pointer into a reference (below). Everything else is safe:
forming, copying, storing, comparing and passing pointers, and the `or` conversion of a
**tied** pointer, whose null check is the one thing that *can* be checked.

**An untied pointer becomes a reference only in `unsafe`** (D-0093 point 11). A pointer is
*tied* (§6.7) when it was made from a place, as `p` above is, or when a safe call returned it
under a tie, written with `in` or elided. So `xs.first() or return` is safe, since the
callee's body is held to its tie. A pointer parameter, a pointer field with no tie, a cast and
C's pointers are untied:

- `ctx.btn or return` is `DZ0418`, and `unsafe { ctx.btn or return }` is the programmer's
  word for it.
- `if let &b = ctx.btn` is the same conversion, in every binding form, and `if let &b =
  unsafe { ctx.btn }` vouches for it.
- A function may not hand an untied pointer out under a tie it cannot back: `return
  ctx.world` from `-> ^mut World in ctx` is `DZ0419`, and `return unsafe { ctx.world }`
  vouches for it.

So a context struct's `^mut World` needs `unsafe` to use, which is honest: that aliasing is
what §6.7 cannot check. With this rule, everything unchecked is written `unsafe`.

**An `unsafe fn`** is one whose callers must uphold something the compiler cannot see, and
calling it needs an `unsafe` block. Its body is checked like any other: an unsafe operation
in it is written in an `unsafe { … }` of its own, so a reader sees which lines vouch for
something, and one added by mistake is refused (`DZ0528`). The `unsafe` on the signature
says what callers promise; a block says what its author does. A function unsafe to call may
do nothing unsafe itself, as one that only wraps bytes later code trusts to be UTF-8.
(T-0613)

```dz
unsafe fn poke(p: ^mut i32, v: i32) { unsafe { p^ = v } }

on start() {
    let mut slot = 0
    let p: ^mut i32 = &mut slot
    unsafe { poke(p, 3) }
    println!("{}", slot)    // 3
}
```

**`unsafe` marks raw memory; it is not a proof.** What happens inside it is vouched for
rather than checked, so a mistake there can break the promise that safe code has no undefined
behaviour (§1.1). It relaxes no other rule: moving out of `p^` is still `DZ0402` inside
`unsafe`. What it buys is that every place a dangling pointer can bite is marked, and that a
container's raw-memory work sits behind the safe interface it offers. Pointers are the escape
hatch, not the everyday tool: shared ownership is the standard library's `Rc<T>`, sole
ownership of a heap value is `Box<T>`, and a reference that notices its target is gone is
`Weak<T>` (§14.5). (D-0016)

### Auto-referencing

Method receivers are auto-referenced: `buf.resize(8)` works, and passes `&mut buf` when
`resize` takes `&mut self`. Free functions are **not** auto-referenced: you write
`resize(&mut buf, 8)`, so that reading a call site tells you whether the callee can modify the
argument.

## 5.3 Arrays, slices, and strings

Arrays hold their elements; slices and text view elements something else owns. The forms:

```dz sketch
[8]f32          fixed-size array; a value type, copied on assignment
&[]f32          slice: { ptr: ^f32, len: usize }; a read-only view, never owns
&mut []f32      the same view, through which elements may be written
const &[]f32    a slice of elements in static storage, such as reflection's tables
(&[]f32)?       a slice that may be absent: the same view, or `none`
[N]T            N may be any compile-time constant expression
```

**A length is worked out while compiling**, from literals, `const`s, an enum's variants with
`as`, a constant array's `.len`, operators, `as` and `if`: `[COLS * ROWS]Tile`, `[Kind::Count as
usize]i32`, `[if SMALL { 8 } else { 64 }]u8`. It has the value the same expression has when the
program runs: each part has its type, and a sum that does not fit it is an error (§5.1). Numbers
that nothing gives a type are `isize`. A length
that is not known while compiling, is no integer, is negative or is more than `isize::MAX` is
`DZ0501`. A local is not known while compiling, and hides a constant of its name here as anywhere
(T-1218). `sizeof(T)` and `T::size` are not constants here: they are the C compiler's to say, as
is a C header's own size.

### Slices

**A slice is borrowed** (D-0093). It views elements something else owns, so it is written as
a reference and lives only where a reference does. A slice in a field or a plain type
argument is `DZ0517`, except inside a `view struct`; a `List<&[]T>` is a view itself (§6.7).
The spellings `[]T`, `[]mut T`, `const []T` and `&[]mut T` are `DZ0577`, which `dz fix`
respells. A `const &[]T` is no view and may be stored. The compiler makes one for reflection's
tables, and `unsafe` code makes one of memory C keeps for good, with `static_slice(p, n)`:
the `n` elements `p` points at, as a C library's table it never frees nor writes (D-0176).
The call is the promise that nothing frees or writes them for the rest of the program, which
the compiler cannot check, so it is `unsafe` (`DZ0528`); a null `p` panics where it is
called.

```dz sketch
/// raygui's icons: a table it never frees, and leaves as it was when it loads another.
pub fn icons() -> const &[][8]u32 {
    return unsafe { static_slice(native::GuiGetIcons() as ^[8]u32, 512) }
}
```

**A slice carries its own writability, exactly as a reference does.** `&[]T` and `&mut []T`
stand to each other as `&T` and `&mut T` do (§5.2). The elements of a `&[]T` cannot be
assigned or `&mut`-borrowed, however the slice itself is bound. A `&mut []T` satisfies a
`&[]T` parameter, and the reverse is rejected. Both are two words wide and identical at run
time; the difference is entirely in the type.

Why not one `[]T` whose writability follows the binding that holds it: a slice is a *view*,
so its binding says nothing about the elements. A `fn fill(dst: &[]f32)` could then never be
written, and there would be no spelling for "you may read these and not write them", which is
the whole reason `&` and `&mut` exist. (D-0022)

**An array given where a slice is wanted is viewed**: `s = xs` is `s = &xs`, with or without
the `&`, and the slice lives as long as the array does (§6.7). One kept past the array's
block is `DZ0413`.

**A constant array built from constants is one object** for the whole program, so a slice of
it, or a reference to a part of it, may be kept anywhere. Its elements may be literals, other
constants, arithmetic on them, enum values, and structs, tuples and arrays of these. One that
calls a function, or whose elements have a drop, is a value made where the constant is used: a
temporary there, which lives to the end of the block (§14.2).

```dz sketch
const N = 5
const SIZES: [2]i32 = [N, N * 2]           // one object
const TABLE: [2]i32 = [compute(), N]       // made at each use
```

**What a constant or a default views is one object too**, where it is built from constants:
the array of `const ROW: &[]i32 = &[1, 2, 3]`, the value of `&P{ x: 3 }`, and what a field's, a
payload's or a parameter's default takes a view of. Nothing holds one that is not, `&[f(), 2]`,
once the constant or default is computed, so handing back a view of it is `DZ0553`. A call in a
constant may view it, `sum(&[f(), 2])`, as the call is over by then. Nor does a default hand back a
view of a static that owns memory, `text: &str = NAMES[0].as_str()`, which is `DZ0553` too: who
leaves the field or the argument out is not told of it, and may clear the static while it reads.

**Indexing an array or slice is bounds-checked in every build**, release included. It is safe
code, so an out-of-range `buf[i]` panics with the file, line, index and length rather than
reading past the end. A loop over `0..xs.len` pays nothing for the check, since the optimiser
proves it redundant. Where the check does cost, the unchecked read is spelled out: `xs.ptr` is
the first element as a pointer, and indexing that is pointer arithmetic, inside `unsafe`.
`.ptr` is as writable as its view: a `&mut []T` or a writable array gives a `^mut T`, and a
`&[]T` or a read-only array a `^T` (§5.2). (D-0037)

**Indexing a `^T` is pointer arithmetic**, as in C: `p[i]` is the `i`th `T` after `p`. It is
never checked, because a pointer carries no length to check against, which is why it is
`unsafe` (§5.2). This is what a container's `m_data[i]` over its `own ^mut T` is (§8.3). A
`^T` is not a sequence, so `for x in p` is an error (`DZ0501`); make a slice when you want one.
Of a pointer to an array or a slice, `p[i]` is an element of that, checked against its length, and
`for x in p` goes over it, as it does over a collection behind a pointer: both in `unsafe` (T-1401).

**A slice of part of a sequence** is written with a range: `xs[a..b]`, `xs[a..]`, `xs[..b]`.
It works on an array, a slice, or a type that implements `Slice` (§11.2), which `List` does.
Both ends are checked when it runs, as an index is: an end past the length, or `a > b`,
panics at the line that cut. On a pointer it is `unsafe` and unchecked, and the end must be
written, since a pointer carries no length. The slice is as writable as what it views: a
`&mut []T`, a `^mut T`, or an array or `List` that may be written gives a `&mut []T`. (D-0050, D-0100)

**Each has a way that does not panic.** `xs.get(i)` is a `(&T)?` and `xs.slice(a, b)` a
`(&[]T)?`, `none` exactly where `xs[i]` and `xs[a..b]` would panic; `get_mut` and `slice_mut`
give writable ones. `xs[a..b]` is for a range the program computed and knows is valid.
`slice` is for one that comes from input, where failure is a case to handle: `let part =
xs.slice(a, b) or return`. An array has its slice's methods, and a writable slice has a
read-only one's too. (D-0100)

**A slice answers `len()` and `is_empty()`** as a `List` does, beside its `len` field, so "how
many" has one spelling on every collection: `world.actors.values().len()`. (D-0134)

Because `?` binds to the type name, `&[]T?` is a slice **of optionals**. A slice that may be
absent is `(&[]T)?`, a reference or nothing, as text that may be absent is `(&str)?` (D-0093,
D-0138).

### Array literals

**An array literal** is a bracketed list, and its type is an array of exactly as many elements
as it lists:

```dz
let a = [1, 2, 3]                  // [3]i32: the length comes from the literal
let b: [4]f32 = [1, 2, 3, 4]       // the elements take the annotation's element type
let grid = [[1, 2], [3, 4]]        // [2][2]i32
let empty: [0]i32 = []
```

Its rules, each of which keeps the literal readable rather than clever:

- **The length is exactly what is written.** `let a: [8]i32 = [1, 2]` is an error naming both
  lengths (`DZ0501`). "The rest is zero" is already spelled `let mut a: [8]i32`, since §6.2
  initialises every value. A short literal would be a second way to say it, with the length
  living only in the annotation.
- **There is no repeat form.** A zeroed array is `let mut a: [1024]f32` and needs no syntax;
  a non-zero fill is a loop or the standard library's `fill`. A `[0; 8]` spelling is not
  available in any case: §2.2 makes `;` a terminator and suppresses terminators after `[`, so
  it could not be told apart from a line break inside the literal.
- **A literal may not be stored as a slice.** `let s: &[]i32 = [1, 2, 3]` is an error
  (`DZ0507`): the array is a temporary, so the slice would point at storage that is already
  gone. Passing one is fine, `f([1, 2, 3])` on an `fn f(xs: &[]i32)`, because the temporary
  outlives the call. This is not lifetime analysis; it is one rule about one certain mistake.
- **Where a collection is wanted, it is that collection**: `let xs: List<i32> = [1, 2, 3]` (§14.2).
- **`[]` where a slice is wanted is an empty slice**, `return []` from a function that gives a
  `&[]T` included. There is no array behind it, so nothing it could outlive: it may be stored,
  returned and kept anywhere. `&[]` is the same there, and `&mut []` where a `&mut []T` is wanted;
  where no slice is, it is a reference to an array of none. (D-0228)

The element type comes from the annotation when there is one, so `[4]f32 = [1, 2, 3, 4]`
gives four `f32`s rather than four `i32`s converted (there are no implicit conversions,
§5.1). With no annotation the elements must agree, and an untyped literal takes the type
the others give it, and must fit it, as a literal written with that type must:
`[x.cos(), -1.0]` with `x: f32` is two `f32`s, and `[b, 300]` with `b: u8` is an error
(`DZ0502`). Where every element is an untyped literal, it defaults as §2.5 says. (D-0024)

A `&` in front changes none of this: `f(&[1, 2])` on an `fn f(xs: &[]u32)` passes two
`u32`s, as `f([1, 2])` does.

### Text

```dz sketch
&str            UTF-8 text borrowed from what owns it: { ptr: ^u8, byte_len: usize }. Never
                owns. Not null-terminated. Immutable.
const &str      text whose bytes are in static storage: a literal's, a constant's.
(&str)?         text that may be absent: the same { ptr, byte_len }, or `none`.
String          stdlib: owning, growable. Written in Dazzle, not builtin.
&cstr           a null-terminated C string borrowed from what owns it, for C interop.
const &cstr     a literal's C string, in static storage.
(&cstr)?        a C string that may be absent: C's `const char *`, `NULL` for `none`.
^cstr           C's own pointer to a C string: untied, and it may be null.
```

**Text is borrowed** (D-0093). A `&str` points into memory that a `String` or a literal owns,
so it is written as a reference and lives only where a reference does: a local, a parameter,
a result. In a field or a plain type argument it is `DZ0517`, except inside a `view struct`
(§6.7). A container with a `view` parameter takes it, `List<&str>`, and is then a view itself
(§6.7, D-0136). The spellings `str`, `str?` or `^str` for `(&str)?`, `const str` for `const
&str`, and `&mut str` are `DZ0575`, which `dz fix` respells.

Text to keep is a `String`, or a `const &str` when it is static. Text that may be absent,
`(&str)?`, is an optional like any other: empty when it is `none`, and `or` gives the `&str`
back. A `String` passed where a `&str` is wanted is its text, borrowed for the call (§7.2). An
implementation for text is written for `&str`: `impl Format for &str`.

**Text says its unit.** UTF-8 text is reached by byte or by character, and a position means
nothing without saying which. So text has no brackets (`s[i]` is `DZ0515`), and every way in
names its unit. Each panics where its `get_` or `slice_` twin gives `none`:

| | panics | `none` instead |
|---|---|---|
| one byte, `u8` | `s.byte(i)` | `s.get_byte(i)` |
| bytes `a..b`, as text | `s.cut_bytes(a, b)` | `s.slice_bytes(a, b)` |
| character `n`, `char` | `s.char(n)` | `s.get_char(n)` |
| characters `a..b`, as text | `s.cut_chars(a, b)` | `s.slice_chars(a, b)` |

`s.byte_len` is the length in bytes, and `s.len()` the length in characters (`s.len` is
`DZ0586`). A byte position is a step: positions from `find` and `split` are bytes. A cut by
bytes also panics, or gives `none`, when an end falls inside a character, so a piece is always
text. Reaching a character reads the text from the start, so it costs time in proportion to
the position, which is why it is a method and never `s[i]`. (D-0100)

```dz
on start() {
    let s = "héllo"
    println!("{} {}", s.byte_len, s.len())   // 6 5
    println!("{}", s.char(1))                // é
    println!("{}", s.cut_chars(1, 3))        // él
    println!("{}", s.get_byte(99) == none)   // true
}
```

**A `&str` is `{ ptr, byte_len }`**, and `s.ptr` and `s.byte_len` read them. Its bytes are
`s as &[]u8`. The way back is `str::from_utf8(bytes)`, a `(&str)?` that is `none` when the
bytes are not well-formed UTF-8. The bytes stay an array's, and may be written while the text is
in use: whatever they are then, a `&str` is read to its own length and no further, and `U+FFFD`
stands for those that are no character (T-1281). `bytes as &str` skips the check and is `unsafe`, as is `p as
&cstr` for a `^u8`. (D-0050)

**Which form panics, by name.** Every sequence, and every container of `std`, reads a
position two ways: the program reads one it computed and knows is valid with the form that
panics, and one that came from input with the form that gives `none`.

| | panics | `none` instead |
|---|---|---|
| one element | `xs[i]` | `xs.get(i)` |
| a range | `xs[a..b]` | `xs.slice(a, b)` |
| a byte or a character of text | `s.byte(i)`, `s.char(n)` | `s.get_byte(i)`, `s.get_char(n)` |
| a range of bytes or characters, as text | `s.cut_bytes(a, b)`, `s.cut_chars(a, b)` | `s.slice_bytes(a, b)`, `s.slice_chars(a, b)` |

`get` and `slice` always mean "or `none`", and `cut` is always the range that panics: it is
the method `xs[a..b]` calls (`Slice::cut`, §11.2). Text has no brackets, so its panicking
forms have names, and they are the short ones for the reason brackets are short: they are
what a program writes for a position it already has, from `find` or `split`. Code that works
on bytes views the text as `s as &[]u8` and uses brackets. A method that takes a position
ends in `_at` and panics as brackets do, where one that takes a key gives `none` (§14.4).
(D-0100)

### Static text: `const &str`

**A `const &str` is text that never dies**: its bytes are in static storage, a literal's or a
constant's. The constness is the reference's, since what it points at never dies. It is the
same `{ ptr, byte_len }` as a `&str`, and the same type in C. It reads as a `&str` wherever a
`const &str` is not wanted (a call, a comparison, `{}`, `.byte_len`), so every implementation
for `&str` is one for `const &str`. A `&str` never becomes a `const &str` (`DZ0501`), since it
may view a `String`. Nor is a `&mut` of a `const &str` a `&mut &str`, or a `&mut []const &str` a
`&mut []&str`: what is written through one is read back as text that never dies.

**A string literal is a `const &str` wherever one is wanted**, as it is a `const &cstr`.
Elsewhere it is a `&str`, so `let mut label = "none"` can later take any text. A `const &str`
value keeps its type where nothing says another: in a `let` with no type, a tuple or an array, the
arms of an `if` or a `switch`, and a type parameter worked out from it (§8.1). Beside a `&str`, all
are `&str`, and so is what an `or` gives whose fallback is one (§9.4). (D-0277) Because nothing kills it, a `const &str` carries no
tie (§6.7) and is no view: it can be returned from anything, held in a field and put in a
container, `List<const &str>`, where a `&str` may not.

```dz
union State {
    Idle{}
    Walking{}

    pub fn name(&self) -> const &str {
        switch self {
            case Idle { return "idle" }
            case Walking { return "walking" }
        }
    }
}

struct Enemy {
    pub kind:  const &str
    pub state: State
}

on start() {
    let mut enemy = Enemy{ kind: "orc", state: State::Walking{} }
    let was = enemy.state.name()
    enemy.state = State::Idle{}     // `was` is still valid: it points into nothing that dies
    println!("{} was {}", enemy.kind, was)
}
```

Only `&str` may follow `const`: `const i32` is `DZ0569`. (D-0092, D-0093)

### C strings

**A C string is borrowed too** (D-0093). It comes in three forms, all a `const char*` in C:

- `&cstr` views what owns it, a `String` say, and is tied to it as any reference is. So it is
  a view (`DZ0517` in a field).
- `const &cstr` is a literal's, which never dies and may be stored.
- `^cstr` is C's own pointer, untied and possibly null: what a C function returns, and what a
  C `const char*` parameter takes, from any of the three. `or` turns a `^cstr` into a
  `&cstr`, and `null` empties one. In `unsafe` it casts to any other pointer type (§10.6).

The spellings `cstr`, `const cstr`, `&mut cstr` and `^mut cstr` are `DZ0578`, which `dz fix`
respells.

String literals live in static storage, with a zero after the last byte. **A string literal is
a C string wherever one is wanted** (a parameter, an annotated `let`, a field) and costs
nothing: the C the compiler writes passes the literal itself, so `rl::InitWindow(1280, 720,
"Dazzle")` is the call it looks like. `"x" as &cstr` says the same explicitly.

The other way, `c as &str` measures a C string and copies nothing. Measuring C's `^cstr` is
`unsafe` (`DZ0528`), since C owns what it points at and it may be null.

A runtime `&str` cannot become a `&cstr` (`DZ0511`): nothing follows its last byte, so a C
string needs a copy, and a copy has to be owned and freed. That owning C string is a
`String`, which keeps a zero after its bytes and frees them when dropped. `String(name)`
copies, and its `as_cstr()` borrows the copy as a `&cstr` (§14.4). A `String` passed as an
argument where a C string is wanted is borrowed that way on its own (§7.2). `s.as_str()`
borrows the text. `s as &cstr` and `s as &str` say the same as those two methods (§10.6).
(D-0039, D-0081, D-0089)

## 5.4 Compound types

Tuples, optionals and function types are built from other types:

```dz sketch
(i32, f32)              tuple
T?                      optional  — see §5.6; built in, not a library type
fn(i32, f32) -> bool    function pointer
fn(&str) !-> i32        a function that may fail (§8.1, §9)
view fn(i32) -> bool    a closure, or a function, of that signature (§7.8)
unsafe fn(i32) -> bool  a function whose call is vouched for, as C's are (below)
```

Tuples exist mainly for multiple return values. They have positional access, `t.0` and
`t.1`, and destructuring, `let (x, y) = point()`, nested as deep as the tuple is: `let ((x,
y), z) = …`. An `if let` takes them apart the same way (§9.4). A tuple is also
what a pack is kept in, `(..T)`, and `..t` spreads one into a call's arguments or another
tuple, `(..t, 3)` (§8.7). A tuple may have any number of elements. One made of elements read from
a container, `(xs[0], xs[1])`, holds their values, as `let x = xs[0]` does (§11.2).

Parentheses around one type group it: `(fn(i32) -> bool)?` is an optional function, as
`(&T)?` is an optional reference, since a `?` after a function type belongs to its result
(§20). (D-0160) So `(usize?)` is `usize?`, wherever it is written, and a tuple of one type has a
comma, `(i32,)`, as its value `(7,)` does.

**Two plain function values compare with `==` and `!=`**, and are equal when they name the
same function. A function value is never null, so it has no default and must be given (§6.2,
D-0180): one that may be absent is `(fn(…) -> T)?`, compared with `none`. Two functions whose code is identical may compare equal where the
linker folds them into one, as MSVC's does in an optimised build (`/OPT:ICF`). A `view fn`
is not compared (DZ0922): it may hold a closure and what it captured, so two have no one
answer. Functions have no order. (D-0167)

**A function value is called through a reference to it as it is by itself**: `handlers[0](x)` on
a `List<fn(i32)>`, and `f(x)` in `for &f in handlers` or `if let &f = by_name.get(&k)`. (D-0182)

**A call through an `unsafe fn(i32) -> bool` is made in `unsafe`** (`DZ0528`). It is the type of a
function pointer C gave (§15.2), which nothing says is of the type its declaration has, and of an
`unsafe fn` named as a value (§5.2). The type carries it, so it holds wherever the value goes: a
local, a field, an optional, a `List`, a generic, a callback's parameter.

- **Any function fits an `unsafe fn(…)`** of its signature, so one type holds C's functions and
  Dazzle's. An `unsafe fn(…)` fits no plain `fn(…)` or `view fn(…)` (`DZ0501`), whose call would
  need no `unsafe`.
- **Knowing what a function is, vouch for it once**, by giving it its type: `unsafe { f as ^void as
  fn(i32) -> bool }` (§10.6) is a plain function after.
- `unsafe` goes before `fn` alone. A `view fn` may be a closure, whose body is checked where it
  stands, so calling one is safe.

(D-0235)

## 5.5 Compile-time type queries

Every type answers a set of queries through `::`. They are evaluated during checking, and an
`if` whose condition is one is folded away:

```dz sketch
T::size                    usize, like sizeof(T)
T::align                   usize
T::name                    &str, the source-level name
T::is_trivially_copyable   bool — no drop, no copy, all fields trivially copyable
T::is_relocatable          bool — a move may copy the bytes and forget the source (§14.3)
T::is_copyable             bool — has an implicit or explicit copy
T::has_drop                bool
i32::MAX, i32::MIN         i32 — an integer type's limits (§5.1)
T::fields                  the fields, only in `#for f in T::fields { … }` (§13.6)
```

`sizeof(T)` and `alignof(T)` are accepted as aliases for `T::size` and `T::align`, because
they read better in allocation code, which is where they almost always appear. They take any
type, one no name spells included: `sizeof(i32?)`, `sizeof([4]f32)`, `sizeof(^Player)`.

A field of one of these names is a value's, `p.size`, and hides nothing: `P::size` is still the query.

Dazzle has no layout model of its own: `T::size` and `T::align` are what the target's C
compiler says, for a struct laid out as §7.3 describes.

## 5.6 Modality

The type sigils answer three separate questions, and keeping them apart is what stops them
composing into unreadable stacks:

| Axis | Spelled | Asks |
|---|---|---|
| **Access** | `^T` `^mut T` `&T` `&mut T` `own ^mut T` `&[]T` `&mut []T` | how do I reach this value? |
| **Responsibility** | `own` | who frees it? |
| **Modality** | `T?` | is the value there at all? |

Access is prefix and modality is postfix, so they never compete for the same position:

```dz sketch
T?              an optional T
(&T)?           a reference or nothing: what a lookup hands back
^T              C's pointer, which may be null
^T?             a pointer to an optional T
&T?             a reference to an optional T; dereferences to T?
&[]T?           a slice of optionals
own ^T?         an owning pointer to an optional T
```

**A reference or nothing is `(&T)?`** (or `(&mut T)?`), an optional like any other. It is
empty when it is `none`, taken apart with `or` and `if let`, and compared with `none`. It is
what a safe lookup hands back, tied as the reference is: `xs.get(i)`, `map.get(&k)` and
`xs.first()` are `(&T)? in self@items`.

- `if let &v = xs.get(i)` and `if let v = xs.get(i)` both bind the `&T` it holds, and `if
  let &mut v` binds the `&mut T` of a `(&mut T)?` (on a `(&T)?` it is `DZ0507`).
- Only safe code makes one, so turning it back into a reference needs no `unsafe`.
- `null` is a C pointer's empty case, not this one's: comparing a `(&T)?` with `null`, or
  returning `null` for one, is an error (`DZ0501`) whose fix writes `none`.
- A generic result `T::Item?` whose instance is a reference is the same `(&T)?`.
- `(^T)?` is not a type: a pointer already says it may be absent.

`^T`, by contrast, is C's pointer, read only in `unsafe` or turned into a reference where its
tie is known (§5.2). (D-0138)

```dz
on start() {
    let mut xs: List<i32>
    xs.push(1)
    if let &v = xs.get(0) { println!("{}", v) }
    if let &mut m = xs.get_mut(0) { m = 3 }
    println!("{} {}", xs[0], xs.get(5) == none)   // 3 true
}
```

Text that may be absent is `(&str)?`, and a slice that may be absent `(&[]T)?`: views that may
be absent are references or nothing too (§5.3). `^str` and `^[]T` are `DZ0575` and `DZ0577`,
which `dz fix` respells.

**A `Nullable` type has no optional either.** A type implementing `Nullable` (§14.5), such as
`Box`, `Rc`, `Weak` or one of a program's own, already says that it may hold nothing. That is
what lets `== null`, `if let` and `or` use it as it is. So `T?` written over one, or over a
parameter bounded by `Nullable`, is `DZ0907`: write `T`. Only what is written is refused. A
generic's own `T?` given such a type stays an optional, as for every other instance, so that a
`List<Box<Node>>`'s `pop` still tells an empty list from a popped `null`; `pop() or null` is
the box. (D-0127)

A pointer has `null`, so it has no optional either, `^cstr`, C's own text, included: `(^cstr)?` is `DZ0907`. A C string that is `none`
where C says `NULL` is a `(&cstr)?` (§5.3). (T-1529)

Fallibility is not in this table because it is not a property of a value. See §9.
