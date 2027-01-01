# 7. Declarations

This section covers what a program declares: bindings, functions, structs, enums, unions,
traits, statics and closures.

## 7.1 Bindings

A binding gives a value a name. `let` declares one that does not change, `let mut` one
that does, and `const` a compile-time constant.

```dz
let x = 5                     // immutable, inferred i32
let mut y: f32 = 1.5          // mutable
const MAX_ENTITIES = 4096     // compile-time constant, no storage
let _ = returns_something()   // explicitly discard
```

- **A tuple is taken apart by a pattern** (§5.4), and its names take `mut` one by one: `let (a, mut
  b) = f()` lets `b` change and not `a`. `let mut (a, b)` marks them all, so the two are not
  written together (`DZ0207`). (D-0229)
- **A `let` without an initialiser needs a type**, and holds that type's default (§6.2):
  `let n: i32` is 0.
- **A `const` takes its type from its value where that says it**: a value made of literals,
  `as` and other constants, so `const MASK = 0xFF as u8` is a `u8` and `const N = 4` an `i32`.
  Any other, a call or a struct's literal say, needs its type written, `const ORIGIN: Point =
  Point{}` (`DZ0521`).
- **A `const` may use others, in any order, and never itself** (`DZ0929`), directly or by way
  of another: it would have no value. Nor may the default of a parameter or a field, which is
  worked out where it is used as a constant is (§7.2, §7.3).
- **A name may be shadowed in an inner scope, never in the same one** (`DZ0306`). A second
  `let b` in one block is far more often a slip than a new value, and nothing else would
  catch it.
- **In a call, a name that holds a function is that function**: `act(10)` calls the parameter
  `act`, and not the module's `fn act`. A name that holds anything else hides no function, so
  `let total = total(xs)` is allowed.

```dz error=DZ0306
on start() {
    let b = 1
    let b = 2
    println!("{}", b)
}
```

## 7.2 Functions

A function is declared with `fn`, its parameters and, after `->`, its result type.

```dz
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    return a + (b - a) * t
}

pub fn find(items: &[]Entity, id: EntityId) -> ^Entity in items { ... }

fn spawn(w: &mut World, pos: Vec3, hp: i32 = 100) -> EntityId { ... }
```

- **A function that returns nothing omits `->`.** Its result type is `void`.
- **A parameter is read-only unless it is written `mut`**, as a `let` is. `fn drain<view T:
  Iterate>(mut it: T)` may step `it`, `fn countdown(mut n: i32)` may count `n` down, and `mut
  rest: &str` may cut `rest` shorter. A parameter taken by value is the function's own copy,
  so writing it changes nothing the caller sees: `mut` is not part of the function's type,
  and a call is written the same either way.
- **A reference parameter takes no `mut`** (`DZ0591`). A reference is never pointed
  elsewhere, and assigning to one writes through it (§5.2): its type, `&mut T`, is already
  what allows the write.
- **A fallible function writes `!->` in place of `->`** (§9). The marker is on the arrow, not
  on the result type, so it lands at a fixed column near the left edge; §9.5 makes the same
  argument for a leading propagation keyword.
- **Default arguments are trailing, and are evaluated at the call site.** That is what lets
  `loc: SourceLocation = #location` name the caller's line rather than the function's.
- **There is no function overloading**: one name, one function (`DZ0302` for a second
  function of the name). (D-0005) Imported C++ overloads are the exception
  (§15.3), because Dazzle does not control those headers.

**Constructors may be overloaded**, on the number and types of their parameters, since
`Rect(w, h)` and `Rect(x, y, w, h)` are the same operation. A call, and a base initialiser
`: Base(…)` (§7.3), picks one constructor in three steps:

1. It keeps the constructors that take that many arguments, **counting those their
   defaults supply**, and whose parameters the arguments fit.
2. If several are kept, it takes the one whose every parameter type the arguments match
   exactly. An untyped literal matches the type it would default to.
3. If more than one is still left, the call is ambiguous (`DZ0538`).

So `Color(r: u8, g: u8, b: u8, a: u8 = 255)` and `Color(gray: f32)` are told apart by
`Color(1, 2, 3)` and `Color(0.5)`, while `Span(from: i32, to: i32 = 0)` beside `Span(len:
i32)` makes `Span(4)` an error.

A parameter whose type names the struct's own type parameter fits whatever that parameter
could be, and nothing else. A bare `value: T` fits any argument, while `items: List<T>` fits
only a `List`. So `BinaryHeap<T>(16)` reaches `capacity: usize`, not `items: List<T>`.

### Evaluation order

**Arguments are evaluated left to right**, each completely before the next. In
`println!("{} {}", touch(), COUNT.hits)`, `touch()` has run by the time `COUNT.hits` is read.
The receiver of a method call is evaluated before its arguments. (D-0049)

**The same holds for every expression with more than one operand**:

- both sides of a binary operator: `read_u8(r) << 8 | read_u8(r)` reads the high byte first;
- the container and the index of `xs[i]`;
- the bounds of a slice or a range;
- the elements of a tuple or an array literal;
- the fields of a struct or union literal, **in the order they are written**, whatever order
  the type declares them in, and after them the defaults it leaves out (§7.3).

`&&` and `||` still skip their right operand when the left one decides. **Nothing else is skipped**, not
even where its type gives the answer: `three().len`, of a function that returns a `[3]i32`, calls it.

**Assignment is the one exception: the value is evaluated before the place it is stored
in.** In `xs[next()] = compute()`, `compute()` runs first. This holds for `=` and for every
compound assignment alike. (D-0049)

### Implicit conversion of arguments

**An argument converts when its type says how.** A type that implements `std`'s
`ImplicitAs<T>` (§14.4) is converted to a `T` where it is passed to a parameter of type `T`,
as if `as T` were written there. `ImplicitAs<T>` requires `As<T>` (§10.6), whose `convert` is
the conversion, and has no method of its own, so what converts silently can always be
written, and means the same:

```dz
impl As<&cstr> for String { fn convert(&self) -> &cstr { return self.as_cstr() } }  // in std
impl ImplicitAs<&cstr> for String {}

rl::DrawText(format!("score {}", score), 10, 12, 24, rl::LIGHTGRAY)   // a String, as a cstr
rl::LoadTexture(path)                                                 // a Path, likewise
```

- **Only arguments convert**: positional and named ones, and those of a variadic call's
  fixed part, whatever the call goes through: a trait object, a `virtual` method or a function
  value too. A `let`, a field, a `return` and an operator's operand never do: the conversion
  is written there, `let c = name as &cstr`. What
  `convert` borrows, as `as_cstr` borrows a string's bytes, is used by the call and cannot be
  kept past it.
- **The argument is borrowed, not moved**, as any `&self` method borrows its receiver, so it
  is still usable after the call. A temporary, such as a `format!`, lives until the call
  returns. A reference to a type that converts converts as the type does.
- **A conversion happens once at most.** A `Pounds` that converts to `Ounces`, which converts
  to `&cstr`, is not a `&cstr`.
- **A conversion never chooses or infers.** A C++ overload set is chosen by exact types
  (§15.3), and a generic parameter is inferred from the argument's own type (§8.1).
- **It is opt-in.** A type with only an `As<T>` converts only where `as` is written. A method
  or constructor never converts on its own, unlike C++'s
  single-argument constructors, which do unless marked `explicit`. Between two number types
  there is none: neither type is a program's own, so only `std` could declare one, and it
  does not (§5.1).

Where an `impl` of `ImplicitAs` may be written follows the orphan rule, which counts the
trait's argument (§7.6): `impl ImplicitAs<Vec2> for b2::b2Vec2` belongs with `Vec2`. (D-0089,
T-0088)

### Variadic parameters

One parameter may take any number of arguments. It is written `name: ..T`, and in the body
it is a read-only slice, `&[]T`:

```dz
fn sum(xs: ..i32) -> i32 {
    let mut t = 0
    for x in xs { t += x }
    return t
}

sum()               // an empty slice
sum(1, 2, 3)        // the arguments, in a temporary array on the caller's stack
sum(..numbers)      // spread: an existing slice or array, passed as it is
```

- **A function has at most one variadic parameter** (`DZ0554`). It has no default, and its
  arguments come after every fixed one.
- **`..xs` spreads a slice or an array**, which is lent and not moved: `names` is its owner's still
  after `show(..names)`. It must then be the only variadic argument
  (`DZ0554`): `sum(1, ..xs)` is an error, so build the slice you want first. Forwarding is
  `inner(..args)`.
- **Arguments are evaluated left to right** like any others. Move-only ones are moved into
  the array, and all are dropped when the call's statement ends.
- **Arguments of different types share a slice through trait references.** With `things:
  ..&Describe`, `tell(cat, 7, Cat{})` borrows each argument as a `&Describe` for the call.
  `..^Describe` works too, though a call through a `^T` is `unsafe` (§5.2).
- **Methods, constructors and generic functions may be variadic.** `fn biggest<T: Ord>(first:
  T, rest: ..T)` infers `T` from the arguments.
- **As a value, a variadic function is a plain `fn(&[]T) -> R`** that takes its slice.
- **Arguments each of its own type**, kept as they are rather than borrowed as one trait, are
  a pack parameter, `args: ..T` where `T` is declared `<..T>` (§8.7). It is the function's
  variadic parameter, under the rules above, and its body sees a tuple. A tuple is spread
  into a call as `..t`, among any of the call's positional arguments; a slice is spread only
  into a variadic slice parameter, as above.

A C variadic function is imported only when it is of `printf`'s kind, and then takes one
text in place of its format and arguments; any other is left out of the import (§15.2,
D-0111). (D-0056)

### Arguments passed by name

**Any parameter may be passed by name, `name: value`**, as a struct literal writes a field
(§7.3). A call of many numbers or flags then says what each is, and a default can be left out
wherever it is:

```dz
fn rect(x: i32, y: i32, w: i32 = 10, h: i32 = 20, color: Color = WHITE) { … }

rect(1, 2)                            // w, h and color by their defaults
rect(1, 2, h: 5)                      // w by its default
rect(y: 2, x: 1, color: RED)          // any order
```

- **Those passed by position come first, then those passed by name, in any order.** Each of
  these is an error (`DZ0558`): a positional argument after a named one, a name the function
  does not have, and a parameter passed twice, by position and by name or by name twice.
- **One with a default may be left out**, whichever others are given; its default is
  evaluated at the call, as any default is, and may kill no static (`DZ0442`, §6.7). One with no
  default must be passed, by position
  or by name (`DZ0504`). A declaration's defaults are still trailing (`DZ0921`).
- **Arguments run in the order they are written**, as a struct literal's fields do, and are
  passed in the order of the parameters; a default left out runs after every argument given.
  `rect(h: f(), x: g(), y: 0)` calls `f` before `g`. A move is checked in that order too:
  `join(b: s.clone(), a: s)` reads `s` before it moves it.
- **Through a trait, a method's parameters are the trait's names; on the type, its
  implementation's.** With `fn area(&self, scale: i32)` in the trait and `fn area(&self,
  factor: i32)` in its `impl`, `t.area(scale: 2)` is the call through `t: &T` where `T: Shape`
  or `t: &Shape`, and `sq.area(factor: 2)` the call on the type itself.
- **The names choose among a type's constructors**, as the count and types of the arguments
  do (§7.3): `Box2(side: 5)` and `Box2(h: 3, w: 4)` call different ones.
- **A function value, a closure and a C parameter its header leaves unnamed have no names**
  (`DZ0558`); pass them by position. The import calls an unnamed C parameter `arg0`, `arg1`,
  … so that it can be shown (§15.2), and that is not a name to pass it by.
- **A public function's parameter names are part of its interface**: renaming one breaks a
  caller that names it.

**The parameters after a variadic one are passed only by name**, since every positional
argument there is one more variadic argument:

```dz
fn total(xs: ..i32, scale: i32 = 1, loc: SourceLocation = #location) -> i32 { … }

total(1, 2, 3)                        // scale is 1, loc this line
total(1, 2, scale: 10)
total(loc: here, scale: 2)            // no variadic arguments at all
```

The parameters before the variadic one are passed by position. (D-0072, D-0177)

### `extern fn`

**`extern fn` declares a function whose body is not Dazzle**: `extern fn monotonic_nanos() ->
u64`, with no braces. It is how `std` reaches the clocks and the file system.

- **Only the standard library may write one** (`DZ0317`), at module level.
- **Its body is C**, part of the runtime the compiler writes beside the program (§16.4).
- **It has no type parameters and is not fallible** (`DZ0556`); the Dazzle function that
  calls it builds any `Error`.

A program reaches C and C++ through a library its `dazzle.toml` imports instead (§15.1). (D-0065)

## 7.3 Structs

A struct is a named group of fields, together with the methods, constructors, constants and
ties (§6.7) that belong to it.

```dz
pub struct Transform {
    position: Vec3
    rotation: Quat = Quat::IDENTITY
    scale:    Vec3 = Vec3{1, 1, 1}

    pub fn matrix(&self) -> Mat4 { ... }
    pub fn translate(&mut self, d: Vec3) { position += d }
}
```

**A field is stored in the value that has it**, so a struct may not hold itself, directly or by way
of an optional, an array, a tuple, a union or another struct: it would have no size (`DZ0928`). A
`Box<Node>` keeps the other value elsewhere, or none, and a `List<Node>` any number of them.

**A method's receiver is its first parameter**: `&self` to read the value, `&mut self` to
change it. The receiver is the only place a method says it changes the value. There is no
`mut fn` (`DZ0214`), which would say it a second time and could disagree (D-0034).

**Inside a method, fields are in scope unqualified** (`position`). `self.position` is also
valid, and is required when a local shadows a field. So a field and a method, or an
associated function, of one type may not share a name (`DZ0585`): a bare `position` would
be ambiguous. Name a getter `get_position()`, or the field `m_position`.

**A field may end with a `,`**, as a variant of an enum or a union and a field of a union's variant may:
`struct Point { x: i32, y: i32 }`, or one to a line with commas or without. So may a constant and an
associated type. It changes nothing, `dz fmt` writes one to a line and no commas, and a method and a tie
have none. (D-0280)

**What is reached as `T::name` is one thing** (`DZ0302`): a type's functions, constants and
variants share one namespace, so no two of them have one name.

**`Self` is the type it is written in**, in a function's signature, its body and a field's type:
in `struct Node<T>`, `Box<Self>` is `Box<Node<T>>`. In a trait it is the type that implements it
(§7.6).

### Methods in `impl` blocks

**A struct's methods may also be written in `impl` blocks**, in any file of the module that
declares the struct, and **an enum's are written there** (§7.4). The rules of a large type can then be
split across files:

```dz
// world.dz
pub struct World {
    m_turn: i32
    m_log: List<String>

    tie @log = m_log@items
}

// combat.dz
impl World {
    pub fn attack(&mut self) kills self@log {
        m_log.push(format!("turn {}: an attack", m_turn))
    }
}
```

- **A method there is the struct's own in every way.** It sees the private fields bare,
  calls the other methods, is called `world.attack()`, and is as public as it says. Its
  names are resolved through its own file's imports.
- **A generic struct's block repeats the struct's parameters**, by the same names and in the
  same order, with no bounds of its own, since the bounds are the struct's: `impl<T> Grid<T>
  { … }` (`DZ0323`).
- **A block holds plain methods and associated functions only** (`DZ0322`). Fields, ties,
  constructors, constants, associated types and `virtual` and `override` methods are written
  in the body, which still says what the type is.
- A struct may have any number of blocks.
- **A type of another module**, a dependency's or `std`'s, gains methods through a trait
  instead (`DZ0320`, §7.6).
- **A union's methods stay in its body** (`DZ0321`), and an enum's, whose body holds its variants
  only, are in a block (§7.4).

See D-0139.

### Associated functions and constants

**A function with no receiver is an associated function.** It belongs to the type, not to a
value of it, and is called through the type: `Quat::from_axis_angle(axis, angle)`,
`Buffer<f32>::with_capacity(8)`. Inside the type, `Self::with_capacity(8)` is the same call, and
`Self::` reaches its constants and variants too. The function has no `self`, so the type's fields
are not in scope in it, and calling one on a value, `q.from_axis_angle(axis, angle)`, is an error (`DZ0520`). Inside the type's own
body a bare `Buffer` means `Buffer<T>`, as everywhere else there.

**A `const` declared in a type is an associated constant**, named through the type:
`Textures::Missing`. It writes its type. Its value is a constant or the address of a static,
`unsafe { &mut MISSING_TEXTURE }`, and nothing that runs code (`DZ0553`). It is evaluated
where it is named, so the address of a `#[thread_local]` static is the naming thread's own.

### Layout

**A struct is laid out as C lays out the same struct.** Its fields are in memory in the order
they are declared, a base's first (see Inheritance below), with the padding and alignment the
target's C compiler gives them. The compiler never reorders fields.

So a Dazzle struct is layout-identical to a C struct that declares the same fields in the
same order, and can be passed to one by pointer. `T::size` and `T::align` (§5.5) are that C
compiler's answer. Two hidden fields are the exceptions, each a pointer:

- **A struct with a `virtual` method**, its own or a base's, holds a pointer to its type's
  table of methods, placed where the first such struct of its chain begins its own fields.
- **A struct whose field keeps its elements in an owner arena** (§14.6) holds a pointer to
  that arena, just before the field. Only a struct with no base and no derived type has one,
  and none that crosses a library's C surface does (§15.5): what an `#[export]` function takes
  or returns, by value or through a pointer, and what that holds. The elements of any other
  are on the heap.

A C struct that mirrors a Dazzle struct writes these too. `T::size` counts them.

Where size matters, order the fields yourself, largest alignment first: `a: u8, b: u64, c:
u8` is 24 bytes, and `b: u64, a: u8, c: u8` is 16. (D-0085)

### Struct literals

```dz
let t = Transform{ position: Vec3{0, 1, 0} }  // unlisted fields take their defaults
let v = Vec3{1, 2, 3}                          // positional, allowed when all fields listed
let s: ButtonState = .Transition{}             // leading-dot inference from expected type
draw_at(.{ x: 10, y: 20 })                     // a struct literal of the type wanted
```

**`.{ … }` is a struct literal whose type is the one wanted**, named or positional:
`draw_at(.{ x: 10, y: 20 })`, `let v: Vec3 = .{1, 2, 3}`, `return .{ x: n }` into a `Point?`.
It is `.Variant`'s rule (§7.4): where nothing says which type, `let p = .{1, 2}`, it is
`DZ0521`, and where the type wanted is not a struct, `DZ0501`. Where a `#[flags]` enum is
wanted it is a set of its flags instead (§7.4). The dot is part of it because a bare `{`
begins a block. (D-0175)

**A literal names every value or none.** One with no name among named ones, `Hero{ hp, name:
n }`, is `DZ0558`, as it is among a call's arguments: a field is named even where its value has
the same name, `hp: hp`.

**An unlisted field takes its default.** That is its own `= …` if it has one, and otherwise
its type's default where the literal is written, as `let x: T` would build it (§6.2): a
number is 0, a `List` empty, a `Point` its own defaults. A field whose type has no default
there must be listed (`DZ0512`): a reference, a view struct, a function value, an enum with no
variant that is 0, and a type whose constructors all take arguments. (D-0132)

**The defaults a literal leaves out run after what it writes**, in the order the type declares them,
a base's first, as a call's do (§7.2). With `struct Job { pub id: i32 = next(); pub kind: i32 }`, `Job{ kind: read() }` calls
`read` and then `next`. A union's variant literal is the same.

A type that has a constructor is not built with a literal (`DZ0543`; see Constructors below).

### Inheritance

**`: Base` after a struct's name names the one struct it inherits from**: `struct Button :
UiElement`. There is one base, never more, and never a trait (`DZ0541`); a trait is
implemented with `impl` (§7.6). (D-0032)

```dz
pub struct UiElement {
    protected rect: Rect
    pub       shown: bool = true

    pub virtual fn draw(&self)               // no body: `UiElement` is abstract
    pub virtual fn hit(&self, p: Vec2) -> bool { return rect.contains(p) }

    pub UiElement(r: Rect) { rect = r }
}

pub struct Button : UiElement {
    pub label: const &str = ""

    pub Button(r: Rect, text: const &str) : UiElement(r) { label = text }

    pub override fn draw(&self) { ... }
    pub override fn hit(&self, p: Vec2) -> bool {
        return UiElement::hit(self, p) && shown
    }
}
```

**A base may be an instance of a generic struct.** `struct Button : Panel<i32>` inherits
`Panel<i32>`: its fields and methods, with `T` read as `i32`. It is built through
`Panel<i32>`'s constructor, `: Panel(clicks)`. A generic derived type may pass its own
parameter on, `struct Slider<T> : Panel<T>`. A `&Button` converts to a `&Panel<i32>` and to
no other instance of `Panel`.

**The base comes first in memory**, so `&Derived` → `&Base` and `^Derived` → `^Base` are
implicit and cost nothing. A **by-value** `Derived` where a `Base` is wanted is a type
mismatch (`DZ0501`): copying it would silently drop everything the derived type adds, which
is C++'s slicing.

**Assigning a whole base through a `&mut Base` writes the base's own fields, and nothing
else**, whatever the reference refers to: `p = Pos{ x: 1, y: 2 }` on a `&mut Pos` moves an
`Actor` there and leaves the rest of it as it was, its `virtual` methods included. What the
base's fields held is dropped (§6.6). `std::replace` and `std::take` do the same. A base read
through a reference is a base: `let q: Pos = p` has a `Pos`'s methods. (D-0191)

**A base's fields and methods are the derived type's**, in scope unqualified inside its
methods exactly as its own are. A base's field or method may not be redeclared (`DZ0542`): a
name means one thing in a type, whichever declaration it came from.

**Constructors.**

- **A base with a constructor must be built through it**, written after the derived
  constructor's parameters: `Button(r: Rect, text: const &str) : UiElement(r) { … }`.
  Leaving it out is an error (`DZ0543`). A view the base keeps, by an `into` of its constructor's, is
  kept by the derived struct, whose constructor says `into` too (§6.7).
- **A base that is a view makes the struct one**, so only a `view struct` inherits from a `view struct`
  or from a `Panel<&str>` (`DZ0517`).
- **A base without a constructor is default-initialised** (§6.2) and needs nothing written,
  though `: Base()` may be written to say so. A field of it whose type has no default is assigned
  by the derived constructor, as its own is (`DZ0590`).
- **A type that has a constructor, its own or an inherited one, is not built with a struct
  literal** (`DZ0543`). The constructor is what establishes the type's invariant, and a
  literal would step around it.
- **The base's arguments are ordinary expressions** over the constructor's parameters,
  including ones that need statements, `: UiElement(r or Rect{})`. They may not hold `return`
  or `or return` (`DZ0552`): the base is built before the constructor begins, so there is
  nothing yet to return from.

**`virtual` and `override`.** A method is dispatched statically unless it says otherwise.

- **`virtual fn` opts a method into runtime dispatch.**
- **`override fn` replaces a base's `virtual` method**, and must match its signature exactly
  (`DZ0544`). Its `kills`, `sends` and result `in` may say less than the base's, never more
  (`DZ0909`), since a call through the base relies on the base's (§6.7). A base that owns no
  memory may still say `in self@home` on a `virtual` method, for an override whose type owns
  some (D-0170), and a `virtual` method whose own body keeps nothing may say `sends` for one that
  does (D-0271).
- **Both are checked in both directions.** An `override` with nothing to override is an error
  (`DZ0544`), and so is a method that redeclares a base's without saying `override`
  (`DZ0542`).
- **A `virtual fn` with no body makes its struct abstract.** There is nothing to call, so no
  value of it can exist, by value, in a field or as a parameter (`DZ0545`). An abstract type
  behind a `&` or a `^` is exactly what it is for. A derived type becomes concrete by
  overriding every body-less `virtual` it inherits.

**`Base::method(self, …)` calls the base's version without virtual dispatch.** That is how an
override builds on what it replaces rather than discarding it. `Base` may have the method from a
base of its own: the call is of the version `Base` has. It reaches the base's
implementation of a trait's method the same way, `Vec2::eq(self, rhs)`, on a receiver that
is a `Vec2` or inherits from one (T-0619).

**`drop` becomes virtual automatically** as soon as a type or one of its bases has a
`virtual` method, so a value destroyed through a base reference runs the right one.

**Implementations are inherited.** A `Button` is `Inspect` if `UiElement` is, and a more
specific `impl Inspect for Button` replaces the inherited one. Dispatch stays static (§7.6):
through a `&UiElement` it is `UiElement`'s implementation that runs. Reaching the derived
behaviour from there is what a `virtual` method is for.

**Except a trait that describes the whole value, to a struct that adds fields** (T-0619).
`Eq`, `Ord`, `Hash`, `Clone` and `Format` are written `#[not_inherited]` (§12.8): a base's
implementation sees only the base's fields, so a `Vec3` inheriting `Vec2`'s `Eq` would be
equal to another whatever their `z`, a `HashSet<Vec3>` would merge distinct values, and
`println!` would print it as a `Vec2`. A derived struct that adds fields implements such a
trait itself, reaching the base's part through the base's implementation; one that adds none
inherits it as any other. A trait of a program's own may be written `#[not_inherited]` too.

```dz
struct Vec2 {
    pub x: f32
    pub y: f32
}

impl Eq for Vec2 {
    fn eq(&self, rhs: &Vec2) -> bool {
        return x == rhs.x && y == rhs.y
    }
}

struct Vec3 : Vec2 {
    pub z: f32
}

impl Eq for Vec3 {
    fn eq(&self, rhs: &Vec3) -> bool {
        return Vec2::eq(self, rhs) && z == rhs.z
    }
}

on start() {
    let a = Vec3{ x: 1, y: 2, z: 3 }
    let b = Vec3{ x: 1, y: 2, z: 99 }
    println!("{}", a == b)   // false; without `impl Eq for Vec3`, `==` is DZ0531
}
```

Rust has no struct inheritance, so each type derives or implements these on its own. Java's
`equals` across subclasses has this trouble, which C#'s records answer with an
`EqualityContract`.

## 7.4 Enums

An enum is a named set of integer constants, its variants.

```dz
pub enum Sprite : u16 {
    None = 0
    Default
    Selected
    Pressed
}

let s = Sprite::Selected
```

- **The backing type is optional**, `i32` by default.
- **Each variant has a name of its own** (`DZ0302`).
- **A variant without `= n` is one more than the one before**, and the first is 0. A value the
  backing type does not hold is refused, written or not (`DZ0502`).
- **A variant's value is any constant an array's length may be** (§5.3): `B = FIRST + 1`, `C =
  1 << 3`, `D = 'a' as u8`, `Both = Mode::Read as i32 | Mode::Write as i32`. A number nothing gives
  a type has the backing type. `sizeof(T)` and `T::size` are not constants here either, and a
  value worked out from itself is `DZ0929`.
- **An enum has methods**, written in an `impl` block of its module and never in its own body (D-0280):

  ```dz
  enum Dir { North, East, South, West }

  impl Dir {
      pub fn is_north(&self) -> bool { return self == Dir::North }
      pub fn first() -> Dir { return Dir::North }
  }
  ```

  They are called as a struct's are, `d.is_north()` and `Dir::first()`, and the rules of a struct's
  block hold (§7.3): plain methods and associated functions only (`DZ0322`), as many blocks as wanted,
  and another module adds methods through a trait. None may have the name of a variant (`DZ0302`), nor
  of what every enum has already, `name`, `variants`, `from_name` and `from_value`, or `has`, `insert`
  and `remove` of a `#[flags]` enum (`DZ0559`).
- **An enum starts as its variant that is 0**, wherever that one is declared: `let s: Sprite` is
  `Sprite::None`. One with no such variant, `enum Failure { Odd = 1  Even }`, has no default, so a
  binding, a field and an array of it are given their values, or are optional, `Failure?` (`DZ0590`,
  §6.2). A `#[flags]` enum starts as 0, no flag, and a C header's as C zeroes it, whatever its
  enumerators are. (D-0192)
- **An enum does not convert implicitly to its backing type** (`DZ0501`); use `as`.
- **A `switch` on an enum must be exhaustive** or carry a `default` arm (`DZ0513`).
- **Two variants with one value are two names of it**, as C headers often have, so an arm that
  names one covers the other: `case Left` or `case Port, Left`, and a second arm for `Port` is
  the same value matched twice (`DZ0548`).

**Every enum implements `Eq`, `Hash` and `Ord`** without an `impl`, like the integers it is
made of. `==` and `<` compare values, so an enum is a `HashMap` key and satisfies `T: Ord`. (D-0054)

**Every enum is also `std`'s `Enum`**, with nothing written. It gives the way back from a
number or a name, the list of variants, and a variant's name:

```dz
let s = Sprite::from_value(n) or return error("no sprite is numbered {}", n)   // Sprite?
let t = Sprite::from_name("Pressed") or Sprite::None                            // as declared
for &v in Sprite::variants() {                                                  // in order
    println!("{} = {}", v.name(), v as u16)                                     // "Selected = 2"
}
fn parse<E: Enum>(n: i64) -> E? { return E::from_value(n) }                     // of any enum
```

- **`as` refuses to turn an integer into an enum** (`DZ0511`), since a number may name no
  variant (D-0094). `from_value` is the checked way, and says so with `none`.
- **`from_value` takes a value of any integer type**, so a `u8` read from a file needs no cast. It
  is compared as the number it is, never cut to the enum's backing type: 256 is `none` for an enum
  over `u8` that has a 0, and `u64::MAX` is `none` for one that has a -1. (D-0231)
- **Where two variants share a value, `from_value` gives the first declared.**
- **`from_name` matches the declared name exactly.**
- **`k.name()` is the variant's name; `Kind::name`, without a call, is the type's** (§5.5).
- **No `impl Enum` may be written**, for an enum or anything else (`DZ0908`).
- **An enum declared by a C or C++ header (§15) has none of these functions.**

See D-0130 and D-0231.

**A variant may be written `.Selected` wherever the enum is already known**, which is most
places worth writing one:

```dz sketch
let s: Sprite = .Selected
fn draw(s: Sprite) { ... }        draw(.Pressed)
if s == .Default { ... }          if .Default == s { ... }
return .None                      Style{ sprite: .Selected }
let s: Sprite = if hot { .Pressed } else { .Default }
```

`Sprite::Selected` always works. It is what you write where there is no expected type to read
the enum from, including `let s = Sprite::Selected`, since a bare `let` has nothing to infer
from (`DZ0521` for `let s = .Selected`).

**`.NAME` is also a constant of the struct wanted**: `.MAROON` where a `Color` is wanted is
`Color::MAROON`, and `draw(.ORIGIN)` passes `Point::ORIGIN`. An enum has no constants of its
own, since no `impl Enum` may be written, so `.NAME` never means two things. (D-0175) The leading dot is the same mechanism a union
variant uses (§7.5), and the same one `.Circle{ radius: 1 }` uses. It is written
`.Selected`, never `Sprite.Selected`, because `.` is the runtime operator and its left side
is always a value (§3.3). (D-0024)

### Flags

**`#[flags]` makes an enum's value any combination of its variants**, as C's flag enums are:

```dz
#[flags]
pub enum ConfigFlags : u32 {
    FLAG_WINDOW_RESIZABLE = 0x4
    FLAG_VSYNC_HINT = 0x40
}

set_config_flags(.FLAG_VSYNC_HINT)                              // one flag
set_config_flags(.{ .FLAG_VSYNC_HINT, .FLAG_WINDOW_RESIZABLE }) // several
let mut f: ConfigFlags = .{}                                    // none of them
f.insert(.FLAG_VSYNC_HINT)
f.remove(.FLAG_WINDOW_RESIZABLE)
if f.has(.FLAG_VSYNC_HINT) { … }
let now = native_bits as ConfigFlags                            // C's, any bits
```

- **Each variant is zero or a single bit** (`DZ0924`): one that is two bits at once would be
  in every combination either is in. A variant without `= n` follows the rule above, so after
  `= 2` comes 3, which is refused.
- **`.{ .A, .B }` is every member's bits together, where the enum is wanted**, and `.{}` none
  of them. The members are values of the enum, `.A` or a local holding one: a member written
  `name: value` is `DZ0501`.
- **A `#[flags]` enum is `std`'s `Flags`**, with nothing written: `f.has(e)` is whether every
  flag of `e` is in `f`, and `f.insert(e)` and `f.remove(e)` change `f`. `==` compares the
  whole value. No `impl Flags` may be written (`DZ0908`).
- **No `switch` matches one** (`DZ0925`), since a combination names no arm, and it is no
  `Enum`: `from_value`, `from_name`, `variants` and `name` are about one variant.
- **A number of any integer type converts to one with `as`**, whatever its bits, which is how
  a value C returns becomes one. It converts to its backing type with `as`, as any enum does.

Why the enum says so, rather than any enum whose values are bits being one: variants are 0,
1, 2 by default, all of which are bits, so `Direction { Up, Down, Left }` would become a set of
flags by accident, and adding a fourth would turn it back. Why not every enum: an enum's
value being exactly one variant is what makes its `switch` exhaustive. (D-0175)

## 7.5 Unions

A `union` is a **tagged** union: a sum type, whose value is one of its variants, and which
knows which one. It is not C's overlapping storage.

```dz
pub union Shape {
    Circle { radius: f32 }
    Rect   { w: f32, h: f32 }
    Point {}                     // no payload
}

let s = Shape::Circle{ radius: 2 }

switch s {
    case Circle(c) { area = PI * c.radius * c.radius }
    case Rect(r)   { area = r.w * r.h }
    case Point     { area = 0 }
}
```

**A variant with no payload is written with empty braces**, `Point {}`, and built as
`Shape::Point` or `Shape::Point{}`. The two are the same for any variant: `Shape::Circle` is
`Shape::Circle{}`, and is refused where a field has no default (`DZ0512`).

**A payload field may have a default**, as a struct field may (§6.2, §7.3): `Rect { w: f32,
h: f32 = 1 }`. The default is checked against the field's type, and a variant literal may
leave the field out, `Shape::Rect{ w: 2 }`. The union's own default is its first variant,
holding that variant's defaults.

### A variant that is an existing struct

**A bare variant names an existing struct.** Written without braces, a variant names a
struct in scope and carries a value of it:

```dz
struct DefaultState {
    pub fn update(&self, input: &Input) -> ButtonState? { … }
}
struct TransitionState {
    pub t: f32 = 0
    pub fn update(&mut self, ctx: &ButtonCtx, btn: &mut Button) -> ButtonState? { … }
}

union ButtonState {
    DefaultState
    TransitionState
}

let s: ButtonState = .TransitionState{}            // built as a `TransitionState` is: `t` is 0
switch s {
    case DefaultState(d)         { d.update(input) }         // `d` is a `DefaultState`
    case TransitionState(&mut t) { t.update(ctx, btn) }
}
```

**The payload is the struct itself**: its fields, defaults, visibility and methods. So a
variant literal is checked as that struct's literal, and a `case` binding has the struct's
type.

**A bare name must name a non-generic struct** (`DZ0551`). A name with no struct of that name
in scope is an error, not an empty variant, and so is one naming an enum, a union, a trait or
a generic struct, which has nowhere to write its arguments. Otherwise a misspelling, or a
struct added or removed elsewhere, would change what the union holds without a word. (D-0045)

**The variant is built as its struct is.** A struct with a constructor has no literal, so its
variant is built through the constructor: `Event::Sound(5)` calls `Sound(5)`, as
`Event::Sound{ id: 5 }` is `Sound{ id: 5 }` for a struct without one. A value already made is
wrapped the same way: `Event::Sound(s)`, when the one argument is a `Sound`, moves `s` into
the union.

### Size, kind and ownership

**A union's size is its largest variant plus a tag, aligned.**

**`Shape::Kind` is a generated enum of the variant names**, so `s.kind()` gives something
cheap to store or compare. **It is not built yet** (T-0319): there is no `Shape::Kind`, and
`s.kind()` is `DZ0520`.

**A union owns its active payload.** A variant may hold a `String`, a `List` or a struct with
a `drop`. The union drops whichever variant is active when it dies, drops the old variant
when a new one is assigned, and moves by moving the active payload. A union is copyable
only when every variant is. (D-0052)

### Methods

**A union may declare methods**, after or among its variants, written as a struct's are:

```dz
union ButtonState {
    DefaultState
    TransitionState
    ChangeSprite

    pub fn name(&self) -> &str in self {
        return switch self {
            case DefaultState { "default" }
            case TransitionState { "transition" }
            case ChangeSprite { "change" }
        }
    }

    pub fn step(&mut self, ctx: &ButtonCtx) kills self {
        let next: ButtonState? = switch self {
            case TransitionState(&mut t) { t.update(ctx) }
            default { none }
        }
        self = next or return                      // replaces the whole union
    }
}
```

- **`self` is the union**, and its payload is reached with `switch self`.
- **A method has the same visibility rules as a struct's** (§4).
- **A method without `self` is called through the union's name**, `ButtonState::initial()`.
- **A union declares variants and methods, nothing else** (`DZ0216`). Its fields are its
  variants, it is built from a variant, and copying and dropping it are already defined by
  its variants (D-0052). So a union has no constructors, `clone` or `drop` of its own.
- **`kind` is taken** by the generated `s.kind()` (`DZ0559`).

See D-0078.

**Untagged, overlapping storage is a C `union`.** One imported from a header keeps that
meaning (§15.2). Should Dazzle code ever need one of its own, it would be a separate
`#[raw] union`.

## 7.6 Traits

A trait names a set of methods and functions a type may implement. A generic bound asks for
it (§8), and a trait object calls it at run time. Beside those it declares associated types (§8.5), and
nothing else: a constant, a field, a constructor, a `tie` or a `virtual` method in a trait or in an
`impl` of one is `DZ0533`.

```dz
pub trait Shape {
    fn area(&self) -> f32
    fn name(&self) -> const &str
}

pub trait Drawable {
    fn bounds(&self) -> Rect
    fn draw(&self, batch: &mut SpriteBatch)

    fn is_visible(&self, cam: &Camera) -> bool {   // default method
        return cam.frustum.contains(self.bounds())
    }
}
```

**In a default body `Self` is whichever type implements the trait, and the trait's name is any
type that does.** In `trait Shape`, `o: &Self` takes another of the implementer's own type and
`o: &Shape` takes any shape. A `&Self` converts to a `&Shape`, as a `&Circle` does; a `&Shape` is
no `&Self`.

A default whose references are right only for some types, one that returns what it got from a local `Self`, is held to
each type that takes it: where it is wrong, for a view struct whose `drop` gives back what it views, the error is at
that `impl`, which writes the method itself (§6.7, T-1404).

### Implementing a trait

**A trait is implemented by an `impl` block**, and checked where it is written:

```dz
pub struct Circle {
    pub r: f32
}

impl Shape for Circle {
    fn area(&self) -> f32 { return 3.14159 * r * r }
    fn name(&self) -> const &str { return "circle" }
}
```

- **The `impl` holds exactly the trait's methods**: every one the trait gives no default for
  (`DZ0532`), with the declared signature (`DZ0533`), and nothing the trait does not declare.
- **It chooses each associated type the trait leaves open** (§8.5).
- **A trait's supertraits need implementations of their own** (`DZ0531`): `impl Ord for S`
  requires an `impl Eq for S` as well.
- **Inside the methods `self` is the type implemented for**, and its fields are in scope
  unqualified, as in the type's own methods (§7.3): all of them when the `impl` is in the
  type's module, and only the `pub` ones otherwise (§4).

### Where an `impl` may be written

**An `impl` is written with the trait, or with the type**: in the module that declares the
trait, or in the one that declares the type, and nowhere else (`DZ0539`). That is what lets
a module add behaviour to a type it did not write, without touching it:

```dz
// the editor module: `Inspect` is its own; `engine::Transform` and `f32` are not
pub trait Inspect { fn inspect(&self, ui: &mut Ui) }

impl Inspect for engine::Transform { fn inspect(&self, ui: &mut Ui) { ... } }
impl Inspect for f32               { fn inspect(&self, ui: &mut Ui) { ... } }
```

It is also what keeps implementations from colliding. Two libraries cannot both implement a
third's trait for a fourth's type, so a program using both is never left to choose. Code
that can see both the trait and the type can always see the implementation that joins them.
To implement someone else's trait for someone else's type, wrap the type in a struct of your
own. (D-0031)

**A trait's type arguments count too.** `impl Mul<Vec2> for f32` and `impl ImplicitAs<Vec2>
for b2::b2Vec2` may be written in the module that declares `Vec2`. The types an `impl` joins
are its type, then each of the trait's arguments in order, and any one declared in the module
is enough. It stays collision-free: two modules could only both write one implementation if
each named the other's type, which would make their dependencies a cycle (§3.2). As in Rust,
a bare type parameter before the module's own type ends the search: `impl<T> Pair<T, Mine>
for Theirs` would also cover `Pair<Yours, Mine>`, which `Yours`'s module could write too. (D-0087)

**An imported header's types belong to the module that carries its recipe** (§15.1). That
module may implement any trait for them, as if it had declared them: `impl Mul for
b2::b2Vec2`, so Box2D's own vector takes `*`. There is one such module in any build, since
two recipes for one library are an error. Methods are not added this way: a struct's
methods are written in its body (§7.3), and the header already wrote this one's. (D-0088)

### Generic implementations

**A generic implementation has type parameters of its own**: `impl<T: Inspect> Inspect for
Buffer<T>` applies to every `Buffer<T>` whose `T` is `Inspect`.

- **An implementation for every type at once**, `impl<T> Inspect for T`, is not allowed
  (`DZ0539`): it would overlap every other implementation of the trait.
- **Nor is one for a pointer type**, `impl Hash for ^Node` (`DZ0539`). A method call reaches
  through a pointer to what it points at (§5.2), so it could never find the implementation.
  To give a pointer behaviour of its own, wrap it in a struct and implement the trait for
  that.
- **Two implementations of one trait that could apply to the same type at the same
  arguments are an error** (`DZ0540`). At different arguments they are how a type takes
  several right-hand sides (§11.2).

**`&T` and `&mut T` may implement a trait whose functions take no `self`.** A trait's
associated types and receiverless functions are never reached through a value, so nothing
is hidden by the reference. It is how generic code asks what it was given, a reference to
read or one to write (§22.8):

```dz sketch
trait Access { view type Pool  fn wrap(pool: &mut Set) -> Pool in pool }
impl<T> Access for &T     { type Pool = Read<T>  … }
impl<T> Access for &mut T { type Pool = Write<T> … }
```

A trait with a method that takes `self` cannot be implemented for a reference (`DZ0539`): a
call of it on a `&T` would reach `T`'s instead. (D-0124)

### Calling a trait's methods and functions

**A type's own method wins over a trait's** of the same name. When two traits both provide a
method, the call names the one it means: `Describe::name(&v)`. `drop` and an `impl Clone`'s
`clone` are never called by name (§6.1); `a.clone()` is the copy. (D-0031)

**A trait's function with no receiver is called on a type** that implements the trait, and
reaches that type's implementation:

```dz
pub trait Zeroed {
    fn zero() -> Self

    fn twice() -> Self {          // in a default, `Self` is the implementer
        let first = Self::zero()
        return first
    }
}

fn make<T: Zeroed>() -> T { return T::zero() }    // through a bound

let s = Small::zero()                             // on a type that implements it
```

- **In an implementation, `Self::zero()` is that implementation's type.**
- **A function, method or variant the type itself declares with the name wins**, as its own
  methods do.
- **`Zeroed::zero()` is an error** (`DZ0504`): the trait alone does not say which
  implementation is meant.
- **Two traits that both give a type a function of one name are ambiguous** at
  `Small::zero()` (`DZ0538`). There is no receiver to pass to `Trait::name(&v)`, so one of
  them is renamed.
- **A trait object cannot hold such a function** (see Dynamic dispatch below).

See D-0123.

### Static and dynamic dispatch

**Static dispatch** happens whenever the trait is a generic bound (§8): the call is
monomorphized and direct.

**A trait is no type of a value.** It is held only behind a `&` or a `^`, and a trait where a value
would be, `List<Shape>`, `[2]Shape`, `Shape?`, a parameter `s: Shape`, is `DZ0545`: write `&Shape`, or
take the type as a parameter, `T: Shape`.

**Dynamic dispatch** happens through `^Trait` or `&Trait`, which is a **fat pointer**, two
words:

```dz
struct TraitPtr {
    data: ^mut void
    vtable: ^VTable
}
```

**An object of a text or a slice** keeps the address of where the view is, as any object does:
`show(&v)` of a `v: &str` is of `v`. Where what it is made of does not say where that is, `&"text"`, an
`x: &&str`, or an `x: &T` of a `view T`, it is of a copy that lives to the end of the block, as what
`&make()` lends does, and may not be handed on past it (`DZ0413`). So a trait's default that hands on an
object of its `&self` is not one that an `impl` for `&str` may take: it writes the method (`DZ0532`).

**The vtable lives in static storage, and the object carries nothing**: no vtable pointer,
no header, no size change. A `Vec3` implementing `Drawable` is still 12 bytes. This is the
principle reflection follows too (§13): metadata sits beside the data, never inside it. (D-0006)
The cost is that `^Drawable` is 16 bytes on a 64-bit target, where
`^Sprite` is 8. The compiler never lets the two be confused, and the editor shows which is
which on hover.

**Each vtable is also reachable by a stable name** in such a build, made of the implementing
type's and the trait's, rather than only by its address. That is what
lets dynamic dispatch go on with the new code after `dz dev` puts it in (§17.6).

**A method with type parameters of its own has no slot in the vtable.** It is one function
per type argument, so it is called on a value whose type is known, or through a bound, and
not through a `^Trait` (`DZ0589`, §8.1). The trait's other methods are called as usual. (D-0108)

**`std`'s `Allocator` is the one exception to the fat pointer.** A `^mut Allocator` is one
word, the allocator's address, and each allocator carries its vtable as a hidden first
field, as a C++ object with `virtual` functions carries its own. Every container stores the
allocator it was placed in (§14.6), so a two-word handle would be paid by every container,
where the hidden field is paid by a few allocators. So only a struct of the
implementation's own module, with no type parameters, no base and no `virtual` method, may
implement `Allocator` (`DZ0587`). The trait is `std`'s alone (§14), so this rule binds
`std`'s own allocators. (D-0103)

## 7.7 Statics

A `static` is a variable declared at module scope. There is one of it for the whole program,
or one per thread with `#[thread_local]`:

```dz
static FRAME_COUNT: u64 = 0
pub static PALETTE: [4]Color = [BLACK, WHITE, RED, BLUE]

#[thread_local]
static SEED: u64 = 1
```

- **The type is written** (`DZ0201` without it). A static is storage that every user of it
  relies on, so it is never inferred from its initialiser.
- **The initialiser is built from constants** (`DZ0553`). That is literals, `const`s,
  `null`, `none`, a function's name, and struct, array, tuple and variant literals of
  those; a collection's literal of those (§14.2); or a constructor called with those: `List<String>()`, `HashMap<String, i32>()`,
  `Atomic<T>(v)`, `Mutex<T>(v)`, `Once<T>(f)` (§22.9, §22.10, §22.13). A function's address
  is fixed before the program starts, as in C. Anything more, a call of a function, is
  filled in from `on start`, or built on first use by a `Once`.
- **A static whose value takes code is built when the program starts, in a fixed order.** A
  constructor runs code, and so may a struct literal, which leaves fields to their defaults,
  a default that may call a constructor; either may read another static. Every such static is built before `on start`'s body runs:
  - a module's statics after those of the modules it uses, so a value can read what its
    module depends on;
  - within a module, in order of declaration;
  - a static read before its turn, by a value built ahead of it, is built where it is read;
  - a static read while it is being built has no value to give, and the program panics,
    naming it.

  A static of constants alone exists before the program runs and costs nothing to read. (D-0094)
- **Reading a static and changing one are both safe, and checked as a parameter is** (§6.7).
  A static is one place for the whole program, so a reference into it dies when something
  kills what it points into. A function that kills memory a static owns says so in its
  `kills` clause, naming the static (`DZ0415` if it does not): `fn add(v: i32) kills
  SCORES.list@items`. Every caller names that kill in its own clause in turn, up to an entry
  point: `on start`, a `#[test]` or a `#[bench]`, which nothing calls. A write that kills
  nothing, such as `FRAME_COUNT += 1`, needs no clause. A kill inside `unsafe` is vouched
  for there and needs none either. (D-0094)
- **Nothing moves out of a static**, and a move-only one is not copied either (`DZ0402`). It
  belongs to the program rather than to any function, exactly as a borrow does.
- **Every static with something to drop is dropped when the program ends**, after `on start`
  returns or on `exit`, if no other thread the program started is still running (§22.11).
  Otherwise none is, as that thread may be using one, and the system takes the memory back: `join`
  the threads where a static's drop matters. The threads behind `parallel` do not count, unless
  `exit` is called inside a block. (D-0186) The order is one the program can rely on:
  - a module's statics before those of the modules it uses, so a drop can still read what
    its module depends on;
  - within a module, in reverse order of declaration.

  Each is reset as it is dropped, as a moved-from value is (§6.4). So a drop that runs later
  and reads a static already dropped sees an empty value, never freed memory. (D-0094)
- **A function that touches a plain static is `#[main_thread]`** (§22.5), as is every
  function calling one, so threads never race on it (`DZ0592`). A `const`, a
  `#[thread_local]` static, a static whose type synchronises (a `Mutex`, an atomic, a
  `Once`) and one touched only inside `unsafe` need nothing. (D-0096)

**A `const` has no storage and is folded into its uses; a `static` is one place in memory.**
`std`'s allocators (§14.2) are statics of its own. (D-0046)

**A C or C++ header's global variable is a static too** (§15.2): read, written and checked as
one, `#[main_thread]` included. The library owns it, so it is built and dropped by C or C++,
not in the order above.

## 7.8 Closures

A **closure** is a function without a name, written where it is used, that may use the
locals around it (D-0112):

```dz
enemies.sort_by(fn(a, b) { return a.hp < b.hp })
let target = player.at
units.sort_by(fn(a, b) { return a.at.distance(target) < b.at.distance(target) })   // reads `target`
```

- **Its parameters' types come from where it is used**, the `view fn` type it is passed as.
  They may also be written, `fn(a: &Enemy, b: &Enemy) -> bool { … }`, and must be where
  nothing gives them (`DZ0910`). So may the result.
- **A `return` in the body returns from the closure.**
- **A closure passed to a generic function whose type parameter only its result mentions**,
  `xs.map(fn(x) { return x * 2 })` for `map<U>(…, f: view fn(Item) -> U)`, and writing no
  result, gives that parameter the type its `return`s give (§8.1, §10.4).
- **One whose body may fail writes `!->`**, `fn(r: i64) !-> i64 { … }`, and is a `view
  fn(i64) !-> i64` (§8.1).
- **What it captures is worked out from use.** A local the body reads is captured as `&`,
  one it writes as `&mut`. Nothing is copied. The editor shows the captures on hover.
- **It is a view** (§6.7). It may be passed down and called, and is placed as a reference is.
  So it is never stored in a field of a struct that is not a view, and never handed to a thread
  that outlives it. A kill of anything it captured ends it, as a kill ends a reference.
- **One that captures anything stays in the function it is written in** (`DZ0413`, T-1633), or in
  the pass of a `parallel for`. What it captured is kept in that function's own frame, so it is not
  returned and not put in what the caller lent, even where what it captured is the caller's, `self`
  or a field of it. One that captures nothing goes anywhere, and so does a function value that this
  function was given.
- **It kills nothing it captured** (`DZ0438`). A body that would, such as one pushing onto a
  captured list, is an error; a write that kills nothing, `total += x`, is fine. The body's
  kills through its own parameters, and of a static, are what its type's `kills` clause says, as
  for a function (§6.7, `DZ0568`); in a default a closure may kill no static, as the default may not.
- **Its type is `view fn(…)`**, one type for every closure of that signature, with clauses
  and `#[main_thread]` as a function type has (§6.7, §22.5): `fn sort_by(&mut self, before:
  view fn(a: &T, b: &T) -> bool) kills self@items`. A value of it is a code pointer and the
  captures' address, so a function taking one is one function, not one per closure (§8.4).
- **A plain function converts to a `view fn` of its signature**, and one that cannot fail
  converts to a `view fn(…) !-> T` (§8.1).

Closures that own what they capture, and so may be stored or given to `spawn`, are not in
the language; D-0112 leaves them for later. In parallel code a closure's captures are
checked as arguments are (§22.7).

## 7.9 Declarations in a function body

A function body may declare a `fn`, a `struct` (or `view struct`), a `union`, an `enum`, a
`const`, and an `impl` for a type declared in the same block (D-0172). A `trait`, a `static`,
a `macro` and an `extern` function are about the module and are declared there, and an `impl`
for any other type is written beside that type (`DZ0325`). A local declaration takes no
`pub`: nothing outside its block can name it.

```dz
fn report(words: &List<String>) {
    struct Parsed {
        pub word: String
        pub length: i64
    }

    impl Format for Parsed {
        fn format(&self, f: &mut Formatter) {
            f.write_str(format!("{}:{}", word, length))
        }
    }

    for &w in words {
        println!("{}", Parsed{ word: w.clone(), length: w.len() as i64 })
    }
}

on start() {
    let mut words = List<String>()
    words.push(String::from("fig"))
    words.push(String::from("kiwi"))
    report(&words)
}
```

```text output
fig:3
kiwi:4
```

- **It is seen in its block and the blocks inside it**, from anywhere in the block, above its
  line too, as a module's declarations are seen in any order (§3). Local functions of one
  block may call one another, and themselves.
- **Its name follows the rule for locals** (§7.1): it may hide a name of the module or of an
  enclosing block, never another of the same block (`DZ0306`). A `let` in an inner block may
  hide a local function or `const` from where it is bound.
- **It belongs to its function's instance.** In a generic function it may use the function's
  type parameters, `T` in a local `struct Pair { a: T, b: T }`, and there is one per instance.
- **A local type's values go anywhere a value goes**, into a `List`, to a generic function,
  returned from a local function; its name does not leave its block, so the enclosing
  function's signature cannot name it. Its methods are in its body, and an `impl` in the
  block may implement a trait for it.
- **Diagnostics name it as written**; the C names it after its function, `app_main__Parsed`.

A local function may use the locals, parameters and `self` of the function around it,
borrowing them at each call as if they were passed (D-0172); the compiler does not build that
yet, and refuses such a use with `DZ0326` (T-0675). Until it does, a local function takes
what it needs as parameters. `Self` of a method around a local declaration, and a local
function or `const` that uses the enclosing function's type parameters as well as declaring
its own, are refused the same way for now.
