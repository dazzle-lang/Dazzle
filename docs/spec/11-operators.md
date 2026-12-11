# 11. Operators

## 11.1 Precedence

Highest to lowest:

```
1   ::  .  ()  []  ^(deref)        postfix
2   -  !  ~  &  &mut  move        prefix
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
14  or                            failure clause (non-associative)
15  =  +=  -=  *=  /=  %=          assignment (statement, not expression)
    &=  |=  ^^=  <<=  >>=
```

Comparison is non-associative: `a < b < c` is a syntax error, not a silent bug. Mixing `&`,
`|`, and `^^` with comparison requires parentheses. `[PROPOSED]`

`or` is non-associative too: `a() or b() or c` is a syntax error (§9.4). `[DECIDED]`

**The bitwise operators assign too**: `x ^^= x >> 33` is `x = x ^^ (x >> 33)`, and `&=`,
`|=`, `<<=` and `>>=` alike, a shift's count taken modulo the width as the operator's is.
They take an integer, as `&`, `|`, `^^`, `<<` and `>>` do, and are not overloaded, since
those operators are not (§11.2). `[DECIDED — T-0473, the user's call, 2026-12-10]`

**A shift's count is any integer.** In `x << k` and `x >> k`, and in `<<=` and `>>=`, `k`
is a number of places, apart from the type of the value it shifts: `x` and `k` may have
different integer types, and the result has `x`'s. `usize << u64` and `i64 >> u8` need no
cast, as they do not in C or Rust. The count is still taken modulo `x`'s width. The other
binary operators take operands of one type (§5.1). `[DECIDED — T-0535, the user's call,
2026-12-11]`

**A `<` after a cast's type compares unless it opens generic arguments that close.**
`k as i64 < max` is `(k as i64) < max`, with no parentheses needed, and so is
`k as i64 < n + 1`: what follows the `<` does not end in a `>`. `x as Wrapper<i32>` is still
a cast to a generic type, and so is `x as Vec<Vec<i32>> < y`, compared after. Nothing
postfix follows a cast, so where the arguments do close, two cases are still comparisons:
an operand straight after the `>`, as in `f(x as T < a, b > c)`, which is two arguments,
and a `>>` written as a shift, `x as T < a >> 2`, which is `(x as T) < (a >> 2)`. Any other
reading as a comparison would be a chained one, which is an error anyway. `[DECIDED]`
(T-0518)

## 11.2 Operator overloading

Overloading is via traits, and only for the operators where a user type genuinely has the
same meaning:

```dz
pub trait Add<Rhs = Self> { type Output; fn add(&self, rhs: Rhs) -> Output }
pub trait Sub<Rhs = Self> { type Output; fn sub(&self, rhs: Rhs) -> Output }
pub trait Mul<Rhs = Self> { type Output; fn mul(&self, rhs: Rhs) -> Output }
pub trait Div<Rhs = Self> { type Output; fn div(&self, rhs: Rhs) -> Output }
pub trait Rem<Rhs = Self> { type Output; fn rem(&self, rhs: Rhs) -> Output }
pub trait Neg              { type Output; fn neg(&self) -> Output }
pub trait Eq               { fn eq(&self, rhs: &Self) -> bool }
pub trait Ord : Eq         { fn cmp(&self, rhs: &Self) -> Ordering }
pub trait Index<I>         { type Output; fn index(&self, i: I) -> &Output in self@* }
pub trait IndexMut<I>      { type Output; fn index_mut(&mut self, i: I) -> &mut Output in self@* }
```

`b[i]` on a user type calls `index_mut` when `b` is a writable place that implements
`IndexMut` — so `b[i] = v` and `b[i] += 1` write through it — and `index` otherwise.

**A `let` with no type takes the element's value**, as one over an array's index does:
`let was = xs[i]` copies a plain-data element, so a later `xs[i] = 5` does not show through
`was`, and `was = 3` is an error, since `was` is not `mut`. A reference is asked for:
`let r = &xs[i]`, or `let r = &mut xs[i]` to change the element. An element that is not plain
data is not copied by a binding, as a `for`'s is not (§10.4): `let s = names[i]` on a
`List<String>` is `DZ0403`, whose fix writes `&names[i]`, and `names[i].clone()` copies it.
**So does an `if` or `switch` arm, or a block,** whose value is such a read and that nothing
gives a type: `let s = if k { xs[0] } else { 4 }` is the element's value, as over an array,
so it joins the literal, and `if k { xs[0] } else { xs[1] }` is a copy, not a reference.
`[DECIDED — D-0140]`

`b[x..y]` on a user type is its `Slice`, and its `SliceMut` where `b` is a writable place,
in the same way (§5.3):

```dz
pub trait Slice    { view type Output; fn cut(&self, from: usize, to: usize?, loc: SourceLocation = #location) -> Output in self }
pub trait SliceMut { view type Output; fn cut_mut(&mut self, from: usize, to: usize?, loc: SourceLocation = #location) -> Output in self }
```

`b[x..]` passes `none` for `to`, which the implementation reads as its length, and `b[..y]`
passes `0` for `from`, so `b` is evaluated once. A range that does not fit panics in `cut`,
at `loc`, the line that cut. `Output` is a view, `&[]T` say. `List` implements them in
`std`; text does not, since a position in text says its unit (§5.3). `[DECIDED — D-0100]`

A game language without `v1 + v2 * scalar` for vectors and matrices is not usable, so this
is not optional. `[DECIDED]`

**The primitives implement them**, so a bound is satisfied by a number exactly as by a user
type — `fn largest<T: Ord>` accepts an `i32`. Every integer and float is `Eq`, `Ord`, `Add`,
`Sub`, `Mul` and `Div`; integers are also `Rem`; signed integers and floats are `Neg`;
`bool` is `Eq`, `char` is `Eq` and `Ord`, and text, `&str`, is `Eq`, `Hash` and `Ord`, by its
bytes as `String` is: `"app" < "apple"`, and a `List<&str>` sorts. Each arithmetic implementation has `Rhs =
Self` and nothing else, since there are no implicit numeric conversions (§5.1). The
operators on these types are still the machine's own — the implementations exist to satisfy
bounds, not to put a call where an `add` instruction was.

**A type may implement one operator trait at several arguments**, one `impl` each, and the
right operand's type picks one — an exact match first, then the type an untyped literal would
default to. Each implementation chooses its own associated types:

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

That is the only overloading there is (§18.5), and the only place it is needed: the argument
whose type decides is right there at the call. A literal that fits several and defaults to
none — `3` against `Mul<i64>` and `Mul<u8>` — is an error asking for its type.
`[DECIDED — §18.27, §18.29]`

**The right-hand side is taken by value, and the comparison side by reference.** That is not
an inconsistency; the two cases want opposite things.

- `Rhs` may be a scalar. `Vec3 : Mul<f32>` is the whole point of the `Rhs` parameter, and a
  `&f32` cannot be read — `&T` reaches through `.` for members and is otherwise not a value
  (§5.2). By value it is also the better signature for what these traits are for: a 4-byte
  copy beats an indirection, and `Vec3`, `Mat4` and friends are copyable by construction.
- `Eq` and `Ord` take `&Self` because **comparing must not consume.** A move-only type
  (§6.3) passed by value would be moved, so `a == b` would destroy `b` — and comparison is
  exactly the operation that has no business doing that. `Self` is the receiver's own type
  there, so it is always something `&` can reach into.

`[DECIDED — §18.25]`

**Not overloadable:** `&&`, `||`, `!` (short-circuiting must stay predictable), `=`
(assignment is defined by §6), `.` and `::`, and there is no `operator()`.

**Compound assignment is overloaded on its own.** On numbers `a += b` is the machine's own,
as it always was. On any other type it is that type's `AddAssign`, which changes `a` in
place, and so `-=`, `*=`, `/=` and `%=` with `SubAssign`, `MulAssign`, `DivAssign` and
`RemAssign`:

```dz
pub trait AddAssign<Rhs = Self> {
    fn add_assign(&mut self, rhs: Rhs) kills self
}

let mut out = String()
out += "rogue "                       // AddAssign<&str>
out += format!("{}\n", version)       // AddAssign<String>
out += '!'                            // AddAssign<char>
```

`std`'s `String` implements `AddAssign` for `&str`, `String` and `char`. A type with an `Add`
does not get `+=` from it: building a new value and assigning it is not what `+=` says, and
a type that wants both writes both. The value is still evaluated before the place, as for
every assignment (§18.49), so `xs[next()] += compute()` runs `compute()` first. An
implementation's `kills` names what its body kills, no more than the trait's `kills self`;
`String`'s is `kills self@text`. `[DECIDED — D-0131]`
