# 8. Generics

A **generic** is a function, struct, union, trait or implementation with type parameters,
written in angle brackets after its name: `Buffer<T>`. Dazzle checks a generic's body once,
at its definition, against what its parameters' bounds allow. It then makes a concrete copy
of the generic for each set of type arguments the program uses, which is called
**monomorphization** (§8.4). The generated C has no generics in it: each instance is plain C,
named for the Dazzle it came from (§16.2).

## 8.1 Declaration and bounds

A **bound** says what a type argument must be able to do: `T: Ord` takes only types that
implement `Ord`, and `K: Hash + Eq` takes types that implement both.

```dz
fn max<T: Ord>(a: T, b: T) -> T in (a@home, b@home) {
    if a > b { return a }             // a `T` moves (§8.2)
    return b
}

pub struct Buffer<T> { ... }

pub struct HashMap<K: Hash + Eq, V> { ... }
```

(`in (a@home, b@home)` says the result lives where `a` or `b` did, §6.7.)

**The body is checked against its bounds alone.** In `max`, `a > b` is legal only because
`Ord` provides it. A call the bounds do not provide, such as `a.frobnicate()`, is an error at
that line inside `max`, naming the bound that is missing, and never at a place that
instantiates `max` (`DZ0531`). The reason for checking at the definition: the editor knows
exactly what `T` can do inside a generic body, so it can complete there, and every error in a
generic is reported in the generic.

**A generic call's type arguments come from its arguments**, or are written, `max<i64>(a, b)`. The arguments
that have a type say them, each one given to a variadic `..T` among them. **A bare number waits for those**:
`max(0, n)` with `n: usize` is of `usize`, as `[0, n]` is (§5.3), and takes its default (§2.5) only where every
argument for `T` is a bare number. One that does not fit is an error at the number (`DZ0502`). (D-0250)

**A type argument is a type of values**, so `void` is none (`DZ0501`), written or worked out: with `run<T>(f:
fn() -> T)`, a function that returns nothing is not one to run. A generic that wants those too has another
beside it, which takes a `fn()`. An associated type (§8.5) is not `void` either. (D-0281)

**Other kinds of parameter** say what they take:

- **`view T`** may be given a view (§6.7). A plain struct given one is then a view where it
  is given one, as `List<&str>` is, and is in everything its constructor was given of a type that
  names `T`, unless an `into` says less. A field that holds a view whatever `T` is needs a
  `view struct` still (`DZ0517`).
- **`ref A`** takes only a `&T` or a `&mut T`, and names the type it points at as `A::Target`
  (§22.8).
- The bounds **`Send`** and **`Share`** say a `T` may cross to another thread (§22.2).

**A type's arguments meet its parameters' bounds wherever it is named** or worked out
(`DZ0531`): in a field, a signature, a `let`, a literal, a static method's path, an `impl`'s head,
inside another type. A trait's do too. So a generic type's own body relies on its bounds, and a
generic that names `Holder<T>`, with `struct Holder<S: Send>`, bounds its own `T: Send`. The one
place that writes no bounds is `impl Drop`, which covers every instance (§6.1): its parameters
have the type's.

**A constructor's type arguments come from its own arguments, then from the type wanted of
it**, wherever one is: a binding's or a `static`'s type, a field's, what is assigned to, a
parameter's, a function's result. They are written where neither says (`DZ0534`).

```dz
struct Party {
    pub names: List<String> = List()              // a `List<String>`
    pub hp: HashMap<i32, i32> = HashMap()
}

on start() {
    let mut xs: List<i32> = List()
    xs.push(1)
    xs = List()                                   // as `xs` is
    let b: Box<i64> = Box(5)                      // a literal takes the type wanted
    let c = Box(2.5)                              // its argument says `Box<f64>`
    let p = Party{}
    println!("{} {}", xs.len(), p.names.len())
}
```

(D-0193)

### Methods with type parameters of their own

**A method may have type parameters of its own**, beside its type's:

```dz
pub struct List<T> {
    pub fn fold<A: Clone>(&self, start: A, step: fn(A, &T) -> A) -> A in start@home { ... }
    pub fn filled<V: Clone>(n: usize, value: V, make: fn(V) -> T) -> List<T> { ... }
}

let total = scores.fold(0, add)                    // A inferred as i32
let widest = names.fold<usize>(0, longest)         // written out
let grid = List<Cell>::filled<u8>(64, 0, to_cell)
```

A call solves them as it solves a generic function's: from the arguments, or as written after
the method's name. Their bounds are checked at the call. The type's own parameters come from
the receiver, or from the path for a method with no receiver. Each combination of type
arguments is an instance of its own (§8.4).

**A `virtual` or `override` method cannot have type parameters of its own** (`DZ0557`). A
vtable slot holds one function, and such a method would be many. (D-0066)

**A trait's method may have them.** Each implementation then has one function per type
argument, made where the call's receiver type is known: a value of a concrete type, a
parameter bounded by the trait, `self` in the trait's own default bodies, or the trait named
in the call. An implementation declares the same type parameters, with the same bounds,
matched by position whatever it names them (`DZ0533` otherwise):

```dz
pub trait Writer {
    fn write<view T: Format>(&mut self, value: T)
    fn count(&self) -> i32
}

impl Writer for Log {
    fn write<view V: Format>(&mut self, value: V) { ... }
    fn count(&self) -> i32 { ... }
}

log.write(3)                    // Log's write<i32>
fn emit<W: Writer>(w: &mut W) { w.write("text") }   // each W's write<&str>
Writer::write<f64>(&mut log, 2.5)
```

**A generic method cannot be called through a trait object**, `^Writer` or `&Writer`
(`DZ0589`). The object's vtable has one function per method, and a generic method is many.
The trait's other methods are called through the object as usual (§7.6). (D-0108)

### Generic functions and methods as values

**A generic function may be taken as a value**, and is instantiated there. Its type arguments
are written, `xs.sort_by(greater<i32>)`, or read off the function type wanted, `let f:
fn(&i32, &i32) -> bool = greater`. Its bounds are checked as at a call.

**So may a method.** It becomes a function whose first parameter is the receiver, taken the
way the method takes it: `Counter::add`, a `&mut self` method, is a `fn(&mut Counter, i32)`. A
method with no receiver is a function of its parameters. A generic type's method is named
with the instance, `Pair<i32>::set_a`. A generic method's own type arguments are written,
`Shelf::count_of<bool>`, or read off the function type wanted, as a generic function's are.
The method's clauses are held to the function type, as a function's are (§6.7).

A function type's parameters must match the function's exactly: a method that takes `&mut
Counter` is not a `fn(&Counter)` (`DZ0501`). A caller through the value passes only what its
type says, so a looser type would let it pass a read-only receiver to a method that writes.

**One parameter may take more than is asked**: a function that takes a `(&T)?` is a `fn(&T)`,
since it is only ever given a `&T`. (D-0227)

```dz sketch
fn show(u: (&Unit)?) { … }

let f: fn(&Unit) = show       // fine: `show` takes any `&Unit`
fn hurt(u: &Unit) { … }
let g: fn((&Unit)?) = hurt    // error[DZ0501]: whoever calls `g` may give it `none`
```

A call through a function value converts nothing, so this holds only where the optional is
stored as the value is: a `&T` or `&mut T`, a function and a `&cstr`. A `fn(i32?)` is not a
`fn(i32)`, nor a `fn((&str)?)` a `fn(&str)`; nor, in a generic body, is a `fn((&T)?)` a `fn(&T)`
for a `T` that may be text. Wrap one in a closure, `fn(n: i32) { f(n) }` (§7.8).

### Function types that may fail

**A function type may fail**, written as a signature is: `fn(text: &str) !-> i32`, `view
fn(r: i64) !-> i64`, `fn() !-> void`. A call through a value of such a type is a fallible
call, handled as a call of the function would be: `f(x) or 0`, `f(x) or return`, and never
left unconsumed (§9.7).

**A function that may fail is stored only in a type that may.** `let f: fn(&str) -> i32 =
parse` is `DZ0501`, since a caller through `f` would never see the failure.

**A function that cannot fail fits a type that may**, where it is named. `let f: fn(i64) !->
i64 = double`, and `apply(double)` for a parameter `fn(i64) !-> i64`, give it a stand-in that
returns its value as a success. A value already of a plain function type does not convert
(`DZ0501`), since nothing was named to make the stand-in from: name the function there, or
make the local or parameter `!->` too. A method value fits the same way. So does a closure,
whose result is written `!->` when its body may fail.

So a function type need not be fallible to be safe to call. A type that may fail is for the
places that must accept functions that do, and those places accept both.

## 8.2 Unbounded parameters

A parameter with no bound can do only what every type can: be moved, default-initialised,
dropped, and asked about with `T::` queries (§5.5). That is enough for a container such as
`Buffer<T>`, which only branches on `T::is_trivially_copyable` and calls `construct` and
`destroy`, both of which work for every type.

**Inside the body, a `T` is never plain data** (§6.3), because being copied is not on that
list. Returning, passing or binding a `T` by value moves it, as any value that owns something
moves (§6.4). The instance may well be `Buffer<f32>`, where a copy would cost nothing, but the
body is checked once, for every `T`, and means one thing for each.

**A `T: Clone` may be cloned**, `x.clone()`. Every cloneable type (§6.3) satisfies `Clone`,
primitives and plain data included, whether or not it has an `impl Clone`. (D-0026, D-0106)

**A container is cloneable exactly when its elements are**, by bounding its `impl Clone`
rather than the container. `impl<T: Clone> Clone for Buffer<T>` gives `Buffer<f32>` a `clone`
and leaves `Buffer<File>` move-only, while `Buffer<File>` stays a perfectly good type. Inside
that `clone`, `T` is `Clone` because the implementation says so. Bounding the struct instead,
`Buffer<T: Clone>`, would shut out every element type that owns a resource. (D-0026)

## 8.3 Compile-time branches

An `if` whose condition is known for each instance is decided per instance, so a generic can
take a fast path for some type arguments:

```dz
impl<T: Clone> Clone for Buffer<T> {
    fn clone(&mut self, other: &Self) {
        m_data = self.take(other.m_cap)         // raw room for `m_cap` elements
        unsafe {
            if T::is_trivially_copyable {
                memcpy(m_data, other.m_data, other.m_len * sizeof(T))
            } else {
                for i in 0..other.m_len { construct(m_data[i], other.m_data[i].clone()) }
            }
        }
        m_cap = other.m_cap
        m_len = other.m_len
    }
}
```

**A condition made only of compile-time queries is folded during monomorphization**: the
dead branch is not emitted and is not in the C output. "Only" means type queries (§5.5),
`bool` constants, `!`, `&&` and `||` over them, and a comparison of two of them, or of two
numbers known so: a pack's `count` and number literals. `size` and `align` are the C
compiler's to know, so a comparison of them, `T::size > 4`, is emitted as it is, for the C
compiler to fold. A condition that also reads a value at run time is an ordinary `if`, and
both branches are emitted.

**Folding happens after checking, not instead of it.** Both branches are checked against the
bounds, for every `T`, exactly as the rest of the body is (§8.1), so a branch that only makes
sense for some `T` is still an error for the others. That is what keeps a generic's errors at
its definition. The `else` branch above clones an element, which it may because the
implementation is bounded `T: Clone` (§8.2).

## 8.4 Monomorphization

Each set of type arguments a generic is used with becomes code of its own. `Buffer<f32>` and
`Buffer<Entity>` become two distinct C structs, and `max<i32>` a C function:

```c
struct engine_Buffer_1_f32 { /* ... */ };
struct engine_Buffer_1_engine_Entity { /* ... */ };
int32_t engine__max__i32(int32_t a, int32_t b);
```

- **An instance is made once per generic and set of type arguments, across the whole
  build.** A type used in forty places is one type, and each of its methods' bodies is
  compiled once (§16.1).
- **A method's own type parameters, and each pack** (§8.7), make instances the same way.
- **Instantiation that never ends is an error** (`DZ0536`): a generic that instantiates itself
  with an ever larger type, `nest<Wrap<T>>` inside `nest<T>`, is stopped once its type
  arguments nest past a fixed depth (32 in `dz`), or are made of more than a fixed number of
  types (512), with the error at the call that asks for the larger instance.
  Because Dazzle makes the instances, the error names Dazzle code.

## 8.5 Associated types

An **associated type** is a type that a trait names but does not choose: each implementer
fills it in. It exists because some traits need to talk about a type that varies with the
implementer, and a generic parameter is the wrong tool for that.

The motivating case is iteration. A trait for "something you can step through" has to say
what it yields, and the answer is different for every container:

```dz
pub trait Iterate {
    view type Item                    // each implementer names this

    fn valid(&self) -> bool           // is there a current element?
    fn get(&mut self) -> Item in self@*   // ...then this is it
    fn advance(&mut self)             // step past it
}
```

Two implementers, two different `Item`s:

```dz
view struct SliceIter<T> {
    m_slice: &[]T
    m_index: usize
    tie @items = m_slice
}

impl<T> Iterate for SliceIter<T> {
    type Item = &T                     // stepping a &[]T yields references into it

    fn valid(&self) -> bool   { return m_index < m_slice.len }
    fn get(&mut self)   -> &T in self@items { return &m_slice[m_index] }
    fn advance(&mut self) { m_index += 1 }
}

struct RangeIter {
    m_current: i32
    m_end:     i32
}

impl Iterate for RangeIter {
    type Item = i32                    // stepping 0..n yields plain i32 values

    fn valid(&self) -> bool   { return m_current < m_end }
    fn get(&mut self)   -> i32    { return m_current }
    fn advance(&mut self) { m_current += 1 }
}
```

`for` works on both, and the loop variable gets the right type, `&Entity` in the first case
and `i32` in the second. `for e in xs` becomes calls of the three methods, and the compiler
reads `Item` off whichever implementer `xs` provides (§10.4):

```dz
for &e in entities { e.draw(&mut batch) }   // e is &Entity
for i in 0..count  { grid[i] = 0 }          // i is i32
```

**Why not `trait Iterate<Item>`?** A generic parameter is chosen by the *caller*,
so `SliceIter<T>` could implement `Iterate<&T>`, `Iterate<T>` and `Iterate<u8>` all at once,
and `for e in xs` would have no way to know which was meant: every loop would need an
annotation. An associated type is chosen by the *implementer*, so each type has exactly one
answer and inference always succeeds. **Generic parameters are inputs; associated types are
outputs.**

**An associated type may carry bounds**, `type Item : Format`, which the implementer's choice
must satisfy (`DZ0531`), and so must a type the trait itself chooses.

**Each implementation chooses its own.** A type that implements one trait at several
arguments answers for each separately: `impl Mul<Vec4> for Mat4` has `type Output = Vec4`, and
`impl Mul<f32> for Mat4` has `type Output = Mat4` (§11.2). (D-0029)

### Associated types in a generic body

**A generic body names an associated type through a bound**, as `T::Item`. It is the type
that `T`'s implementation chooses, whatever that turns out to be:

```dz
fn first<view T: Iterate>(it: &mut T) -> T::Item in it@* {
    return it.get()
}

fn each<C: Iterable>(xs: &C, f: fn(C::Iter::Item)) {
    for x in xs { f(x) }                      // x is a C::Iter::Item, moved into `f`
}

impl<view I: Iterate> Iterate for Numbered<I> {
    type Item = (usize, I::Item)              // built from the inner iterator's
    …
}
```

A container's iterator is a view of it, a `view struct`, so a generic that may be given one
takes a `view` parameter. The associated types `Iterate::Item` and `Iterable::Iter` are
`view type`s for the same reason (§6.7, D-0093). A plain `T` is never a view.

- **It comes from a bound.** `T::Item` is valid because `T: Iterate` and `Iterate` declares
  `type Item`; a supertrait's declarations count too. A name no bound declares is an error
  (`DZ0560`). So is a name two bounds declare, since each answers it separately: `T: Mul<f32>
  + Mul<i32>` has two `Output`s (`DZ0561`). A projection's own bounds reach further:
  `Iterable` declares `type Iter : Iterate`, so `C::Iter::Item` is a type too.
- **Inside the body, it is checked once, like `T` itself** (§8.1). `T::Item` is one type
  wherever it is reached from `T`, and a different type from `U::Item`. It can do what the
  trait's bounds on `type Item` say, and nothing more: `Iterate` puts none on `Item`, so a
  `T::Item` is moved, never copied (§8.2), and has no methods.
- **At an instance, it is the implementation's choice.** `first(&mut it)` on a `list.iter()`
  returns a `&i32`, because `SliceIter<i32>` chose `type Item = &i32`. A caller sees that
  type, never the projection. `T::Output` for a number is the number: `i32 + i32` is an `i32`
  (§11.2).

### Why three methods and not one `next() -> Item?`

The one-method form is what every `Option`-returning iterator uses, and it does not work in
Dazzle. It uses absence as the signal that iteration has ended, so the signal lives **inside
the item's own values**:

- If `Item` is `^T`, `Item?` is `(^T)?`, the nesting §5.6 bans, because `^T` already spells
  absence as `null`. Collapsing it to `^T` makes "there is no element 3" and "element 3 is a
  null pointer" the same value, so a loop over a `&[]^Entity` would stop at the first null
  element instead of yielding it.
- If `Item` is itself `T?`, `Item?` is `T??`. Either that collapses, and a `none` *element*
  ends the loop early, the same bug, or nested optionals have to become a real type.

Languages with the one-method form get away with it because `Option<Option<T>>` and
`Option<&T>` are distinct types there. Dazzle gives pointers exactly one spelling for absence
(D-0015), and that rules the one-method form out.

Asking "is there one" apart from "what is it" removes the overlap: `valid` answers the first,
`get` the second, and `Item` is never wrapped. So `Item` may be **any** type, `&T`, `&mut T`,
`^T`, `T?` or a tuple, and a null or `none` element is just a value. It is also the shape of
an ordinary C loop, a test, the body and a step, so the generated code is a plain loop rather
than a test of an optional on every pass.

The cost is three methods per implementer instead of one, and an iterator has to hold its
current position where `get` can read it. That is natural for slices, ranges, arrays and
maps. An iterator that must fetch a value to discover whether there is one has to keep it
inside itself until `get` asks. (D-0021)

## 8.6 Why Dazzle monomorphizes instead of emitting C++ templates

**Dazzle makes every instance of a generic itself** (§8.4), and hands its backend only
concrete code. The alternative is to leave instantiation to the backend, as a C++ backend
could by emitting `template<typename T> struct Buffer { … }`. That would mean less work in
`dz` and output closer to the source, and it is the wrong trade, for four reasons. C, the
backend there is (§16), has no generics at all, but the reasons are about the language, not
about C:

1. **It would undo definition-site checking.** Dazzle checks `Buffer<T>`'s body once, against
   `T`'s bounds (§8.1). A backend that instantiated it would check it again for every type
   argument, and any mismatch between its rules and Dazzle's would surface as an error in
   *generated* code the user never wrote. Principle 4 (§1) exists to prevent exactly that.
2. **Compile time.** Template instantiation is among the slowest things a C++ compiler does,
   and a game full of `Buffer<T>`, `HashMap<K, V>` and `Array<T>` would pay for it on every
   build. A plain struct per instance costs the C compiler almost nothing, which is
   principle 6.
3. **Bounds have no equivalent there.** C++17 has no way to say `T: Ord + Hash` (concepts are
   C++20), so a bound violation that slipped past Dazzle would become a deep instantiation
   error instead of a clean one.
4. **Compile-time branches (§8.3) would get subtler.** Dazzle simply does not emit the dead
   branch. A template would depend on `if constexpr`, which requires the discarded branch to
   still be well-formed for every dependent `T`: a rule that is easy to break, with exactly
   the error messages Dazzle is avoiding.

The cost of monomorphizing is a pass in the compiler, a bounded and well-understood amount of
work, and more generated text. The output stays readable because each instance is a plain C
struct or function named for its Dazzle origin (§16.2):

```c
struct engine_Buffer_1_f32 { /* ... */ };
```

See D-0014.

## 8.7 Type parameter packs

A generic may take **any number of types**, as a C++ parameter pack does. `..T` declares the
**pack**. `args: ..T` takes the rest of a call's arguments, each of its own type. In the body,
`args` is the tuple `(..T)`, and `..args` spreads it back into a call:

```dz
fn spawn<..A: Send>(entry: fn(..A), args: ..A) -> Thread { … }

fn physics_thread(inbox: Inbox, outbox: Outbox) { … }

let t = spawn(physics_thread, inbox, outbox)      // A is the pack Inbox, Outbox
```

| C++ | Dazzle |
|---|---|
| `template <class... Ts>` | `<..T>`, `<..T: Send>` |
| `Ts... args` | `args: ..T` |
| `std::tuple<Ts...>` | `(..T)` |
| `f(args...)`, `std::apply(f, t)` | `f(..args)`, `f(..t)` |
| `f(g(args)...)` | `f(..g(args))` |
| `std::tuple<Opt<Ts>...>` | `(..Opt<T>)` |
| `sizeof...(Ts)` | `countof(T)` |

### Declaring and writing a pack

- **The pack is declared last**, and a parameter list has at most one. A function, a method,
  a struct, a union, a trait and an implementation may each declare one. Its bounds hold of
  every type in it. Type arguments written past the fixed ones are the pack's,
  `spawn<Inbox, Outbox>(…)`, `Query<Position, Velocity>`; with none, the pack is empty.
- **`..T` is written inside a list of types**: a tuple `(..T)` or `(i32, ..T)`, a function
  type's parameters `fn(..T) -> R`, a generic's arguments `Query<..T>`. `T` alone is not a
  type.
- **`..R`, where `R` names the pack, is `R` once for each of its types.** `(..T?)` with `T`
  the pack `i32, f64` is `(i32?, f64?)`. In `R`, `T` stands for one type of the pack, with the
  pack's bounds.
- **`..R per P` is `R` once for each type of the pack `P`**, where `R` need not name `P`.
  `rows: (..usize per A)` holds a `usize` for each type of `A`, so a struct can keep a value
  per element of its pack, as a query keeps a row per storage. It is the type a pattern over
  `A` makes when what it makes does not depend on the element, `(..pools.len(),)`. (D-0121)
- **A pack parameter**, `args: ..T` where `T` is a pack, is the function's variadic parameter
  (§7.2). A function has at most one of either kind, after the fixed parameters; any
  parameter after it is passed by name. `xs: ..R`, where `R` names the pack, takes one `R`
  for each of its types, and the body sees `(..R)`: `fn all<..T>(xs: ..T?)` called as
  `all(a, b)` with `a: i32?` and `b: f64?` makes `T` the pack `i32, f64`. `xs: ..T` is a
  variadic slice when `T` is any other type. Taken as a value, the function has a parameter
  for each of the pack's types: `spawn<Inbox, Outbox>` is a `fn(fn(Inbox, Outbox), Inbox,
  Outbox) -> Thread`.

### Spreads and patterns

- **A spread `..t` of a place passes a tuple's elements** as that many arguments, each moved
  unless it is plain data, as a call passes any value. Any tuple may be spread, a pack's or
  not, `(i32, ..T, bool)` included, any number of times, among a call's positional arguments
  or in a tuple literal, `(..t, 3)`. A slice is still spread only into a variadic slice
  parameter (§7.2).
- **A pattern `..e`**, where `e` is not a place and names a pack's tuple, is `e` once for each
  element, the tuple's name standing for the element: `show(..describe(args))` calls
  `describe` on each element and passes the results. The pattern is checked once, against
  the pack's bounds (§8.1), and compiled once per element. It may stand wherever a spread
  may, and in a variadic slice parameter, where it folds: `total(..args.size())` sums the
  sizes. It is made of calls, operators, fields, literals and `or`; a block, a branch or a
  formatting macro goes in a function the pattern calls.
- **A pattern may name several tuples of one pack**, and walks them in step, each name
  standing for its own tuple's element: `..pools.value(rows)`, with `pools: (..A)` and `rows:
  (..usize per A)`, reads each pool at its own row. Tuples of one pack are as long as each
  other, which is checked once, where the pattern is written. Tuples of two packs, whose
  lengths may differ, are not walked together (`DZ0903`). (D-0121)
- **`or` in a pattern** takes, after it, a value, `..pools.row_of(e) or 0`, or a way out:
  `return`, `break`, `continue`, `unreachable` or `panic`. A block, `or { … }`, is not allowed
  in a pattern. The copies run in the order of the pack's types, so a way out leaves after the
  copies before it have run: `rows = (..pools.row_of(e) or return false,)` asks no pool after
  the first that lacks `e`, and `rows` is written only when every pool has it. A value an
  earlier copy made is dropped on the way out. This lets a pattern call a fallible function,
  `(..A::open(world) or return,)`, each failure passed on. A leading `..` takes an `or` with
  its operand, `..x or y` is `..(x or y)`, since a range cannot fail. (D-0121)
- **Where a pattern moves an element, it takes the element, and the tuple with it.** A tuple typed
  `(..R)`, such as a field `(..A::Pool)`, is walked as `(..A)` is, each element an `R`, and an
  element is as writable as its tuple. A one-element tuple needs its comma, `(..e,)`, since
  `(..e)` is a parenthesised range.
- **A pattern that names no pack's tuple repeats over a pack's types alone**: once for each
  type of the one pack it names, `(..A::open(world),)` or `total(..A::width())`. Either way
  the pattern runs once per type, so a value it moves that is not the element is gone for the
  second (`DZ0401`). (D-0124)

### Counting, inference and instances

- **`countof(T)`** is how many types the pack `T` holds, a constant of each instance. It is
  not a member of the tuple, since inside a pattern `args.len()` is each element's own.
- **Inference** reads the pack off what its parameter is given, or off a function type,
  patterns included: `fn(..A?)` matched with `fn(i32?, f64?)` makes `A` the pack `i32, f64`.
- **Each pack a generic is given is its own instance** (§8.4). A value of `(..T)` may be
  moved, stored, dropped and spread, and crosses to another thread when the bounds say so. (D-0121)
