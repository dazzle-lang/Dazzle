# 11. Operators

This section says how tightly each operator binds (§11.1), and which operators a type of a
program's own may give a meaning to, through which traits (§11.2).

## 11.1 Precedence

Operators bind in this order, highest first:

```
1   ::  .  ()  []  ^(deref)        postfix
2   -  !  ~  &  &mut              prefix
3   as                             cast
4   *  /  %
5   +  -
6   <<  >>
7   &                              bitwise and
8   ^^                             bitwise xor
9   |                              bitwise or
10  ..  ..=                        range
11  <  >  <=  >=  ==  !=           comparison (non-associative)
12  &&
13  ||
14  or                            failure clause
15  =  +=  -=  *=  /=  %=          assignment (statement, not expression)
    &=  |=  ^^=  <<=  >>=
```

**Comparison does not chain.** `a < b < c` is an error (DZ0205), where C reads it as
`(a < b) < c`, a silent bug.

**A value compared with itself is a warning**, `DZ0923`: `x == x`, `p.hp < p.hp` or `f == f`
does not depend on the value, and is most often another variable meant on one side. The
operands are one local, or one path of fields and dereferences from it; an element read twice
is not, nor a call made twice. A float's `x != x` is how C asks whether `x` is NaN, which
Dazzle asks with `x.is_nan()`, and the warning says so.

**A bitwise operator mixed with a comparison needs parentheses.** `(a & b) == c`
says what it means; `a & b == c` is refused (DZ0222), and so are `|` and `^^` beside any
comparison, on either side. Dazzle binds `&` tighter than `==`, as the table says, so the
bare form would be `(a & b) == c`; C, C++ and Rust read the same text as `a & (b == c)`, and
one reader or the other would be misled. (D-0168)

**`or` reads from the left**: `a or b or c` is `(a or b) or c`, which is for a chain of `T?`; any
other is an error (§9.4).

**The bitwise operators assign too.** `x ^^= x >> 33` is `x = x ^^ (x >> 33)`, and `&=`,
`|=`, `<<=` and `>>=` are alike. They take integers, as `&`, `|`, `^^`, `<<` and `>>` do
(DZ0514 for any other operand). None of them is overloaded, since those operators are not
(§11.2).

**A shift's count is any integer.** In `x << k` and `x >> k`, and in `<<=` and `>>=`, `k` is a
number of places, apart from the type of the value it shifts. So `x` and `k` may have
different integer types, and the result has `x`'s: `usize << u64` and `i64 >> u8` need no
cast, as in C and Rust. The count is taken modulo `x`'s width. Every other binary operator
takes two operands of one type (§5.1).

**A `<` after a cast compares, unless it opens generic arguments that close.**
`k as i64 < max` is `(k as i64) < max`, and so is `k as i64 < n + 1`, since nothing after
the `<` ends in a `>`. `x as Wrapper<i32>` is a cast to a generic type, and so is
`x as Vec<Vec<i32>> < y`, which then compares. Where the arguments would close, two cases
still compare, since nothing postfix may follow a cast:

- an operand straight after the `>`: `f(x as T < a, b > c)` is two arguments;
- a `>>` that reads as a shift: `x as T < a >> 2` is `(x as T) < (a >> 2)`.

Any other reading as a comparison would be a chained one, which is an error anyway.

```dz
on start() {
    let mut h: u64 = 12345678901
    h ^^= h >> 33               // h = h ^^ (h >> 33)
    let n: usize = 1
    let k: u8 = 3
    let wide = n << k           // a usize: the count may be any integer
    let max: i64 = 10
    if k as i64 < max {         // (k as i64) < max
        println!("{} {}", h, wide)
    }
}
```

## 11.2 Operator overloading

A type of a program's own gives meaning to an operator by implementing one of `std`'s
operator traits. Only the operators below can be overloaded, and only where a user type
means the same thing a number does.

```dz
pub trait Add<Rhs = Self> { type Output; fn add(&self, rhs: Rhs) -> Output }
pub trait Sub<Rhs = Self> { type Output; fn sub(&self, rhs: Rhs) -> Output }
pub trait Mul<Rhs = Self> { type Output; fn mul(&self, rhs: Rhs) -> Output }
pub trait Div<Rhs = Self> { type Output; fn div(&self, rhs: Rhs) -> Output }
pub trait Rem<Rhs = Self> { type Output; fn rem(&self, rhs: Rhs) -> Output }
pub trait Neg              { type Output; fn neg(&self) -> Output }
pub trait Eq               { fn eq(&self, rhs: &Self) -> bool }
pub trait Ord : Eq         { fn cmp(&self, rhs: &Self) -> Ordering }
pub trait Index<I>         { view type Output; fn index(&self, i: I, loc: SourceLocation = #location) -> &Output in self@* }
pub trait IndexMut<I>      { view type Output; fn index_mut(&mut self, i: I, loc: SourceLocation = #location) -> &mut Output in self@* }
```

A game language without `v1 + v2 * scalar` for vectors and matrices is not usable, so this
is not optional.

`b[i]` passes `loc`, the line that indexed, so an index out of range panics there and not
inside the container's `index`, as `cut`'s range does (T-0576). An implementation declares
it, and may ignore it.

An imported C++ class's operators are its operator traits, so `a + b` and `grid[i]` reach its
`operator+` and `operator[]` (§15.2).

### The primitives implement them

A bound is satisfied by a number exactly as by a user type: `fn largest<T: Ord>` accepts an
`i32`.

- Every integer and float is `Eq`, `Ord`, `Add`, `Sub`, `Mul`, `Div` and `Rem`.
- Signed integers and floats are `Neg`.
- `bool` is `Eq`, and `char` is `Eq` and `Ord`.
- Text, `&str`, is `Eq`, `Hash` and `Ord`, by its bytes, as `String` is: `"app" < "apple"`,
  and a `List<&str>` sorts.

Each arithmetic implementation has `Rhs = Self` and no other, since there are no implicit
numeric conversions (§5.1). The operators on these types are still the machine's own: the
implementations exist to satisfy bounds, not to put a call where an `add` instruction was.

**A float's `cmp` puts NaN last, and its `eq` calls NaN equal to NaN** (T-0620). Every NaN
is after every number and equal to every other NaN, and `-0.0` equals `0.0`, so `cmp` and
`eq` agree with `<` and `==` everywhere but on NaN. That makes `Ord` a total order on
floats: `xs.sort()`, `max`, a `BinaryHeap` and every `T: Ord` body order a list holding a
NaN the same wherever the NaN started, and a `T: Eq` body finds a NaN it was given. The
operators on a float are still IEEE 754's, where a NaN is not equal to itself and is neither
below nor above anything; `x.is_nan()` asks.

```dz
let zero: f64 = 0.0
let nan = zero / zero
println!("{}", nan == nan)          // false: the operator is IEEE's
println!("{}", nan.eq(&nan))        // true: the trait's
println!("{}", nan.cmp(&1.0) == Ordering::Greater)   // true: NaN sorts last
```

Rust makes floats only `PartialEq` and `PartialOrd` and has `total_cmp` beside them, so a
`Vec<f64>` does not `sort()`; here it does, and the cost is one test for NaN where two
values are not ordered.

### Two arrays

**`==` and `!=` compare two arrays of one length whose element type has `==`** (D-0230): they are
equal when each element equals the one in its place. The elements are asked in order, up to the
first that differs, each by its own `==`: a struct's `Eq`, a number's operator, an array's own.
So an array that holds a NaN is not equal to itself. Neither side is copied or moved.

```dz
on start() {
    let a = [1, 2, 3]
    let mut b = a
    println!("{}", a == b)              // true
    b[2] = 9
    println!("{}", a != b)              // true
    println!("{}", [[1, 2], [3, 4]] == [[1, 2], [3, 4]])   // true
}
```

An element with no `==`, an optional say, or a struct with no `Eq`, is `DZ0531`, and two lengths
are `DZ0514`. An array has the operator and is not `Eq`: a `T: Eq` bound does not take one, and
arrays have no order. A slice has no `==`.

### Two tuples

**`==` and `!=` compare two tuples of one type, part by part** (D-0287), up to the first two that differ, as
an array's elements are: `(1, "a") == (1, "a")`. A part with no `==` is `DZ0531`. A tuple has no order.

**A tuple is `Eq` where each of its parts is, and `Hash` where each is**, so one can be a map's key and be given to a
`T: Eq` body. Its parts are then asked by the trait, for which a NaN equals itself (above).

```dz
let mut tiles = HashMap<(i32, i32), Tile>()
tiles.insert((3, 4), .Wall)
if tiles.contains(&(x, y)) { … }
```

### One operator, several right-hand types

A type may implement one operator trait at several arguments, one `impl` each. The right
operand's type picks the implementation: an exact match first, then the type an untyped
literal would default to. A compound assignment is chosen the same way, so the `2` of
`v *= 2` is the `f32` of `MulAssign<f32>` where `MulAssign<Vec2>` is implemented too. A
number on the left of a struct, `2.0 * v`, is the number's implementation for that struct,
`impl Mul<Vec2> for f32`, which the struct's module may write (§7.6); an untyped number
there takes the type of the one number that has such an implementation. Each
implementation chooses its own associated types:

```dz
impl Mul<f32> for Vec2 {
    type Output = Vec2
    fn mul(&self, rhs: f32) -> Vec2 { return Vec2{ x: x * rhs, y: y * rhs } }
}
impl Mul<Vec2> for Vec2 {
    type Output = Vec2
    fn mul(&self, rhs: Vec2) -> Vec2 { return Vec2{ x: x * rhs.x, y: y * rhs.y } }
}
impl Mul<Vec4> for Mat4 {
    type Output = Vec4                 // Mat4 × Vec4 is a Vec4, while Mat4 × f32 is a Mat4
    fn mul(&self, rhs: Vec4) -> Vec4 { ... }
}
let a = v * 2.0      // Mul<f32>
let b = v * w        // Mul<Vec2>
```

This is the only overloading Dazzle has (D-0005), and the only place it is needed: the
argument whose type decides is right there at the call. A literal that fits several
implementations and defaults to none of them, `3` against `Mul<i64>` and `Mul<u8>`, is an
error asking for its type (DZ0538). (D-0027, D-0029)

### The right-hand side by value, the compared side by reference

The arithmetic traits take `Rhs` by value, and `Eq` and `Ord` take `&Self`. The two cases want
opposite things:

- **`Rhs` may be a scalar.** `Vec3 : Mul<f32>` is what the `Rhs` parameter is for. By value
  is also the better signature for the types these traits serve: a 4-byte copy beats an
  indirection, and `Vec3`, `Mat4` and the like are plain data (§6.3).
- **Comparing must not consume.** A move-only type (§6.3) passed by value would be moved,
  so `a == b` would destroy `b`. `Self` is the receiver's own type there, so `&` can always
  reach it.

See D-0025.

### Indexing

`b[i]` on a user type calls `index_mut` where `b` is a writable place that implements
`IndexMut`, so `b[i] = v` and `b[i] += 1` write through it. Anywhere else it calls `index`.

**A `let` with no type takes the element's value**, as it does over an array's index:

- `let was = xs[i]` copies a plain-data element, so a later `xs[i] = 5` does not show
  through `was`. `was = 3` is an error, since `was` is not `mut`.
- An element that is a view is that view: `let w = words[1]` on a `List<&str>` points into the
  text, not the list, and may be kept after the list is gone (§6.7).
- A reference is asked for: `let r = &xs[i]`, or `let r = &mut xs[i]` to change the
  element.
- An element that is not plain data is not copied by a binding, as a `for`'s is not (§10.4),
  nor moved out, since it is not the function's to reset (§6.4). `let s = names[i]` on a
  `List<String>` is `DZ0402`, whose fix writes `&names[i]`; `names[i].clone()` copies it.
- **An `if` or `switch` arm, or a block, whose value is such a read** and that nothing gives a
  type, is the element's value too. `let s = if k { xs[0] } else { 4 }` is the element's
  value, as over an array, so it joins the literal; `if k { xs[0] } else { xs[1] }` is a copy,
  not a reference.
- **A part of a tuple or an array literal** that nothing gives a type is too. `let t = (xs[0],
  xs[1])` holds two values, so it swaps: `xs[0] = t.1` and `xs[1] = t.0`. `(names[0], 1)` on a
  `List<String>` is `DZ0402`, and `(&names[0], 1)` refers to the element.
- **An argument that decides a type parameter** is the element's value where it is plain data:
  `bigger(xs[0], 5)` compares two `i32`s.

See D-0140, D-0178.

### Slicing

`b[x..y]` on a user type calls its `Slice`, or its `SliceMut` where `b` is a writable place
(§5.3):

```dz
pub trait Slice    { view type Output; fn cut(&self, from: usize, to: usize?, loc: SourceLocation = #location) -> Output in self@* }
pub trait SliceMut { view type Output; fn cut_mut(&mut self, from: usize, to: usize?, loc: SourceLocation = #location) -> Output in self@* }
```

`b[x..]` passes `none` for `to`, which the implementation reads as its length. `b[..y]`
passes `0` for `from`, so `b` is evaluated once. A range that does not fit panics in `cut`,
at `loc`, the line that cut. `Output` is a view, `&[]T` say. `List` implements both in
`std`. Text does not, since a position in text says its unit (§5.3). (D-0100)

### Compound assignment

**Compound assignment is overloaded on its own.** On numbers `a += b` is the machine's own.
On any other type it calls that type's `AddAssign`, which changes `a` in place. `-=`, `*=`,
`/=` and `%=` call `SubAssign`, `MulAssign`, `DivAssign` and `RemAssign`:

```dz
pub trait AddAssign<Rhs = Self> {
    fn add_assign(&mut self, rhs: Rhs) kills self
}

let mut out = String()
out += "rogue "                       // AddAssign<&str>
out += format!("{}\n", version)       // AddAssign<String>
out += '!'                            // AddAssign<char>
```

- `std`'s `String` implements `AddAssign` for `&str`, `String` and `char`.
- **A type with an `Add` does not get `+=` from it.** Building a new value and assigning it
  is not what `+=` says, so a type that wants both writes both.
- The value is evaluated before the place, as in every assignment (§7.2, D-0049):
  `xs[next()] += compute()` runs `compute()` first.
- An implementation's `kills` names what its body kills, no more than the trait's
  `kills self`. `String`'s is `kills self@text`.

See D-0131.

### What cannot be overloaded

`&&`, `||` and `!`, so short-circuiting stays predictable; `=`, since assignment is defined
by §6; `.` and `::`. There is no `operator()`. The bitwise operators `&`, `|`, `^^`, `<<`
and `>>`, and their compound assignments, have no trait: they take integers only (§11.1).
