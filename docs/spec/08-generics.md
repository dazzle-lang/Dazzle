# 8. Generics

Generics are **checked at the definition site** and **monomorphized by Dazzle** into
concrete C++ types. They do not become C++ templates. `[DECIDED]`

## 8.1 Declaration and bounds

```dz
fn max<T: Ord>(a: T, b: T) -> T {
    if a > b { return a }             // a `T` moves (§8.2)
    return b
}

pub struct Buffer<T> { ... }

pub struct HashMap<K: Hash + Eq, V> { ... }
```

The body of `max` is checked once, against `T: Ord` alone. `a > b` is legal only because
`Ord` provides it. `a.frobnicate()` is an error reported at the line inside `max`, naming
the missing bound — not at the instantiation.

This is the whole reason for the choice: **the LSP can complete inside a generic body**,
because it knows exactly what `T` can do.

Two more kinds of parameter say what they take: **`view T`**, which may be given a view
(§6.7; on a plain struct, the struct is then a view where it is given one, as `List<&str>`
is), and **`ref A`**, which takes only a `&T` or a `&mut T`, and names the type it points
at as `A::Target` (§22.8). The bounds `Send` and `Share` say a `T` may cross to another
thread (§22.2).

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

They are solved at each call exactly as a generic function's are — from the arguments, or
written after the name — and their bounds are checked there. The type's own parameters
come from the receiver, or from the path for a function without one. Each combination
is its own instance (§8.4).

A `virtual` or `override` method **cannot** have type parameters of its own (`DZ0557`): a
vtable slot is one function. `[DECIDED — §18.66]`

**A trait's method may**, and each implementation then has one function per type argument,
made where the call's receiver type is known: a value of a concrete type, a parameter
bounded by the trait, `self` in the trait's own default bodies, or the trait named in the
call. An implementation declares the same type parameters, matched by position whatever it
names them, with the same bounds (`DZ0533` otherwise):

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

**Through a trait object** — `^Writer`, `&Writer` — a generic method cannot be called
(`DZ0589`): the object's vtable has one function per method, and this one is many. The
trait's other methods are called through it as before (§7.6). `[DECIDED — D-0108]`

**A generic function may be taken as a value**, instantiated there: `xs.sort_by(greater<i32>)`
writes its arguments, and `let f: fn(&i32, &i32) -> bool = greater` reads them off the
function type wanted. Its bounds are checked as at a call.

**So may a method**, as a function whose first parameter is the receiver, taken the way the
method takes it: `Counter::add`, a `&mut self` method, is a `fn(&mut Counter, i32)`, and a
method with no receiver is a function of its parameters. A generic type's method is named
with the instance, `Pair<i32>::set_a`, and a generic method's own arguments are written,
`Shelf::count_of<bool>`, or read off the function type wanted, as a generic function's are.
The method's clauses are held to the function type, as a function's are (§6.7). A function
type's parameters match the function's exactly: one that takes `&mut Counter` is not a
`fn(&Counter)`, since a caller through the value passes only what the type says
(`DZ0501`). `[DECIDED — T-0261, r162]`

**A function type may fail**, written as a signature is: `fn(text: &str) !-> i32`, `view
fn(r: i64) !-> i64`, `fn() !-> void`. A call through a value of it is a fallible call, handled
as a call of the function would be: `f(x) or 0`, `f(x) or return`, and never left unconsumed
(§9.7). A function that may fail is stored only in such a type: `let f: fn(&str) -> i32 =
parse` is `DZ0501`, since a caller through it would never see the failure. **A function that
cannot fail fits one that may**, where it is named: `let f: fn(i64) !-> i64 = double` and
`apply(double)` for a parameter `fn(i64) !-> i64` give it a stand-in that returns its value as
a success. A value already of a plain function type does not convert, as nothing was named to
make the stand-in from (`DZ0501`): name the function there, or make the local or parameter
`!->` too. A method value fits the same way, and so does a closure, whose result is written
`!->` when its body may fail. So a function type need not be fallible to be safe to call: a
type that may fail is for the places that must accept functions that do, and the others take
both. `[DECIDED — T-0344, r213]`

## 8.2 Unbounded parameters

`Buffer<T>` has no bound, so `T` supports only what every type supports: being moved,
default-initialised, dropped, and queried via `T::` (§5.5). That is precisely enough for
`Buffer` — your implementation only ever branches on `T::is_trivially_copyable` and calls
`construct` / `destroy`, all of which are universal.

Being *copied* is not on that list, so inside the body a `T` is never plain data (§6.3):
returning, passing or binding a `T` by value moves it, as any value that owns something
moves (§6.4). The instantiation may well be `Buffer<f32>`, where a copy would have been free
— but the body is checked once, for every `T`, and means one thing for each.

A bound says otherwise: **a `T: Clone` may be cloned**, `x.clone()`. Every cloneable type
(§6.3) satisfies `Clone`, primitives and plain data included, whether or not it has an
`impl Clone`. `[DECIDED — §18.26, D-0106]`

**A container is cloneable exactly when its elements are** by bounding its `impl Clone`
rather than the container: `impl<T: Clone> Clone for Buffer<T>` gives `Buffer<f32>` a
`clone` and leaves `Buffer<File>` move-only — while `Buffer<File>` remains a perfectly good
type. Bounding the struct instead, `Buffer<T: Clone>`, would shut out every element that owns
a resource. Inside that `clone`, `T` is `Clone` because the implementation says so.
`[DECIDED — §18.26]`

## 8.3 Compile-time branches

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

A condition made only of compile-time queries is folded during monomorphization: the dead
branch is not emitted and not present in the C output. "Only" means type queries (§5.5),
`bool` constants, and `!`, `&&` and `||` over them; a condition that also reads a runtime
value is an ordinary `if`, and both branches are emitted. `[PROPOSED]`

Folding happens *after* checking, not instead of it. Both branches are checked against the
bounds, for every `T`, exactly as the rest of the body is (§8.1) — a branch that only makes
sense for some `T` is still an error in the others. That is what keeps a generic's errors at
its definition. The `else` branch above clones an element, which it may because the
implementation is bounded `T: Clone` (§8.2).

## 8.4 Monomorphization

`Buffer<f32>` and `Buffer<Entity>` become two distinct C++ structs:

```cpp
struct dz_engine_Buffer__f32 { /* ... */ };
struct dz_engine_Buffer__engine_Entity { /* ... */ };
```

Instantiations are cached per (generic, type-arguments) pair across the whole build, so a
type used in forty places is emitted once. Because Dazzle drives this rather than C++,
recursive instantiation depth is bounded by the compiler with a clear diagnostic instead of
a template-depth error.

## 8.5 Associated types

An **associated type** is a type that a trait names but does not choose — each implementer
fills it in. It exists because some traits need to talk about a type that varies per
implementer, and a generic parameter is the wrong tool for that.

The motivating case is iteration. A trait for "something you can step through" has to say
what it yields, but that answer is different for every container:

```dz
pub trait Iterate {
    type Item                       // "each implementer names this"

    fn valid(&self) -> bool         // is there a current element?
    fn get(&mut self) -> Item           // ...then this is it
    fn advance(&mut self)       // step past it
}
```

Two implementers, two different `Item`s:

```dz
struct SliceIter<T> {
    m_slice: &[]T
    m_index: usize
    tie @items = m_slice
}

impl<T> Iterate for SliceIter<T> {
    type Item = &T                     // stepping a []T yields references into it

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

Now `for` works on both, and the loop variable gets the right type — `&Entity` in the first
case, `i32` in the second — because `for e in xs` desugars to the three calls and the
compiler reads `Item` off whichever implementer `xs` provides (§10.4):

```dz
for &e in entities { e.draw(&mut batch) }   // e is &Entity
for i in 0..count  { grid[i] = 0 }          // i is i32
```

**Why not just `trait Iterate<Item>`?** Because a generic parameter is chosen by the
*caller*, so `SliceIter<T>` could then implement `Iterate<&T>` *and* `Iterate<T>` *and*
`Iterate<u8>` all at once, and `for e in xs` would have no way to know which one you meant —
every use would need an annotation. An associated type is chosen by the *implementer*, so
there is exactly one answer per type and inference always succeeds. That is the entire
distinction: **generic parameters are inputs, associated types are outputs.** `[PROPOSED]`

Associated types may also carry bounds (`type Item : Format`), which the implementer must
satisfy.

**Each implementation chooses its own.** A type implementing one trait at several arguments
answers for each separately: `impl Mul<Vec4> for Mat4` has `type Output = Vec4`, and `impl
Mul<f32> for Mat4` has `type Output = Mat4` (§11.2). `[DECIDED — §18.29]`

**A generic body names an associated type through a bound**, as `T::Item`. It is the type
`T`'s implementation chooses, whatever that turns out to be:

```dz
fn first<view T: Iterate>(it: &mut T) -> T::Item {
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
takes a `view` parameter, and the associated types `Iterate::Item` and `Iterable::Iter` are
`view type`s (§6.7, D-0093). A plain `T` is never a view.

- **It comes from a bound.** `T::Item` is valid because `T: Iterate` and `Iterate` declares
  `type Item`; supertraits count. A name no bound declares is an error (`DZ0560`), and so is
  a name two bounds declare, since each answers it separately — `T: Mul<f32> + Mul<i32>`
  has two `Output`s (`DZ0561`). A projection's own bounds reach further: `Iterable` declares
  `type Iter : Iterate`, so `C::Iter::Item` is a type too.
- **Inside the body, it is checked once, like `T` itself** (§8.1). `T::Item` is one type
  wherever it is reached from `T`, and a different type from `U::Item`. It can do what the
  trait's bounds on `type Item` say, and nothing more: `Iterate` puts none on `Item`, so a
  `T::Item` is moved, never copied (§8.2), and has no methods.
- **At an instance, it is the implementation's choice.** `first(&mut it)` of a `list.iter()` returns a
  `&i32`, because `SliceIter<i32>` chose `type Item = &i32`; a caller sees that type, never
  the projection. `T::Output` for a number is the number: `i32 + i32` is an `i32` (§11.2).

`[DECIDED]`

**Why three methods and not one `next() -> Item?`.** The one-method form is what every
`Option`-returning iterator does, and it does not work here. It uses absence as the
end-of-iteration signal, which means the signal lives **inside the item's own value
domain**:

- If `Item` is `^T`, `Item?` is `(^T)?` — the nesting §5.6 bans, because `^T` already spells
  absence as `null`. Collapsing it to `^T` makes "there is no element 3" and "element 3 is a
  null pointer" the same value, so iterating a `[]^Entity` would stop at the first null
  element instead of yielding it.
- If `Item` is itself `T?`, `Item?` is `T??`. Either that collapses — and a `none` *element*
  ends the loop early, the identical bug — or nested optionals have to become a real type.

Languages that use the one-method form get away with it because `Option<Option<T>>` and
`Option<&T>` are distinct types there. Dazzle deliberately gave pointers exactly one
spelling for absence (§18.15), and that choice is what rules the one-method form out.

Separating "is there one" from "what is it" removes the overlap entirely: `valid` answers
the first question, `get` the second, and `Item` is never wrapped, so it may be **any** type
— `&T`, `&mut T`, `^T`, `T?`, a tuple — and a null or `none` element is just a value. It is
also the shape a C++ `for (it = …; it.valid(); it.advance())` loop already has, so the
generated code is an ordinary loop rather than a repeated optional test (§16.2).

The cost is three methods per implementer instead of one, and an iterator has to hold its
current position somewhere `get` can read it. That is natural for slices, ranges, arrays and
maps; an iterator that must fetch a value in order to discover whether one exists has to
buffer it internally. `[DECIDED — §18.21]`

## 8.6 Why Dazzle monomorphizes instead of emitting C++ templates

Dazzle compiled to C++ until 0.4, and its output is C now (§16, D-0145), which has no
templates, so the question no longer arises; this is why it was settled this way while it
did, and the reasons under it still hold for any backend. The obvious alternative to §8.4 is to emit `template<typename T> struct Buffer { … }` and
let the C++ compiler do the instantiation. It would mean less codegen work and more
idiomatic output. It is still the wrong trade, for four reasons — but the reasoning is
worth stating, because "let C++ do it" is the right answer for *most* of this language and
it is important to be clear about why this is the exception.

Dazzle delegates to C++ wherever C++ does a job **once per construct**: destructors,
destruction order, copy constructors, `offsetof`, temporary lifetime, overload resolution in
imported headers. Templates are the opposite — C++ does that work **once per instantiation,
expensively, and with bad diagnostics**. That is the whole distinction.

1. **It would undo the reason you chose definition-site generics.** We check `Buffer<T>`'s
   body once, against `T`'s bounds (§8.1). If we then hand a template to C++, C++ re-checks
   it at every instantiation — and any mismatch between our type system and C++'s surfaces
   as a template error pointing into *generated* code the user never wrote. Principle 4 (§1)
   exists specifically to prevent that.
2. **Compile time.** Template instantiation is among the slowest things a C++ compiler
   does. A game codebase full of `Buffer<T>`, `HashMap<K,V>`, and `Array<T>` pays that cost
   on every build. Emitting plain structs means the C++ compiler does almost no work per
   instantiation, which is principle 6.
3. **Trait bounds have no C++17 equivalent.** `T: Ord + Hash` would have to be dropped on
   the floor (concepts are C++20, and §16.5 targets C++17 for console compatibility), so any
   bound violation that slipped past us would become a deep instantiation error instead of a
   clean one.
4. **The compile-time branch folding you just approved (§8.3) gets subtler.** With
   monomorphization we simply do not emit the dead branch. With templates we would depend on
   `if constexpr`, which requires the discarded branch to still be well-formed for every
   dependent `T` — a rule that is easy to violate and produces exactly the error messages
   we are trying to avoid.

The cost of monomorphizing is a mono pass in the compiler (a bounded, well-understood
amount of work) and more generated text. Output readability is preserved by emitting
each instantiation as a plain struct named for its Dazzle origin (§16.2):

```c
struct engine_Buffer_1_f32 { /* ... */ };
```

`[DECIDED — §18.14]`

## 8.7 Type parameter packs

A generic may take **any number of types**, as a C++ parameter pack does. `..T` declares the
pack; `args: ..T` takes the rest of a call's arguments, each of its own type; and in the body
`args` is the tuple `(..T)`, which `..args` spreads back into a call:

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

- **The pack is declared last**, and a list has at most one. A function, a method, a struct,
  a union, a trait and an implementation may each declare one. Its bounds hold of every type
  in it. Type arguments written past the fixed ones are the pack's, `spawn<Inbox, Outbox>(…)`,
  `Query<Position, Velocity>`; none is an empty pack.
- **`..T` is written inside a list of types**: a tuple `(..T)` or `(i32, ..T)`, a function
  type's parameters `fn(..T) -> R`, a generic's arguments `Query<..T>`. `T` alone is not a
  type.
- **`..R`, where `R` names the pack, is `R` once for each of its types**: `(..T?)` with `T`
  the pack `i32, f64` is `(i32?, f64?)`. In `R`, `T` is one type of the pack, with the pack's
  bounds.
- **`..R per P` is `R` once for each type of the pack `P`**, where `R` need not name it:
  `rows: (..usize per A)` holds a `usize` for each type of `A`, so a struct can keep a value
  per element of its pack, as a query keeps a row per storage. It is the type a pattern over
  `A` makes when what it makes does not depend on the element, `(..pools.len(),)`.
  `[DECIDED — T-0520]`
- **A pack parameter**, `args: ..T` where `T` is a pack, is the function's variadic parameter
  (§7.2): at most one of either kind, after the fixed parameters, any after it passed by name.
  `xs: ..R`, where `R` names the pack, takes one `R` for each of its types, and the body sees
  `(..R)`: `fn all<..T>(xs: ..T?)` called as `all(a, b)` with `a: i32?` and `b: f64?` makes `T`
  the pack `i32, f64`.
  `xs: ..T` is a variadic slice when `T` is any other type. As a value the function takes the
  pack's types as parameters of their own: `spawn<Inbox, Outbox>` is a
  `fn(fn(Inbox, Outbox), Inbox, Outbox) -> Thread`.
- **A spread `..t` of a place passes a tuple's elements** as that many arguments, each moved
  unless it is plain data, as a call passes any value. Any tuple may be spread, a pack's or not,
  `(i32, ..T, bool)` included, any number of times, among a call's positional arguments or in a
  tuple literal, `(..t, 3)`. A slice is still spread only into a variadic slice parameter (§7.2).
- **A pattern `..e`**, where `e` is not a place and names a pack's tuple, is `e` once for each
  element, the tuple's name standing for the element: `show(..describe(args))` calls
  `describe` on each and passes the results. The pattern is checked once, against the pack's
  bounds (§8.1), and compiled once per element. It may stand wherever a spread may, and in a
  variadic slice parameter, where it folds: `total(..args.size())` sums the sizes. It is made
  of calls, operators, fields, literals and `or`; a block, a branch or a formatting macro goes
  in a function the pattern calls.
- **A pattern may name several tuples of one pack**, and walks them in step, each name
  standing for its own tuple's element: `..pools.value(rows)`, with `pools: (..A)` and
  `rows: (..usize per A)`, reads each pool at its own row. They are of one pack, so they are
  as long as each other, checked once where the pattern is written. Tuples of two packs, whose
  lengths may differ, are not walked together (`DZ0903`). `[DECIDED — T-0520]`
- **`or` in a pattern** takes, after it, a value, `..pools.row_of(e) or 0`, or a way out:
  `return`, `break`, `continue`, `unreachable` or `panic`. A block, `or { … }`, is not a
  pattern's. The copies run in the order of the pack's types, so a way out leaves after the
  copies before it have run: `rows = (..pools.row_of(e) or return false,)` asks no pool after
  the first that lacks `e`, and `rows` is written only when every pool has it. A value a copy
  made before the way out is dropped on it. It lets a pattern call a fallible function,
  `(..A::open(world) or return,)`, each failure passed on. A leading `..` takes an `or` with its
  operand, `..x or y` is `..(x or y)`, since a range cannot fail. `[DECIDED — T-0520]` It takes an element where it moves one, and the tuple with
  it. A tuple typed `(..R)`, such as a field `(..A::Pool)`, is walked as `(..A)` is, each
  element an `R`, and an element is as writable as its tuple. A one-entry tuple takes its
  comma, `(..e,)`, since `(..e)` is a parenthesised range.
- **A pattern repeats over a pack's types alone**, where it names no pack's tuple: once for
  each type of the one pack it names, `(..A::open(world),)` or `total(..A::width())`.
  Either way the pattern runs once per type, so a value it moves that is not the element is
  gone for the second (DZ0401).
  `[DECIDED — D-0124]`
- **`countof(T)`** is how many types the pack `T` holds, a constant of each instance. It is
  not a member of the tuple, since inside a pattern `args.len()` is each element's own.
- **Inference** reads the pack off what its parameter is given, or off a function type,
  patterns included: `fn(..A?)` matched with `fn(i32?, f64?)` makes `A` the pack `i32, f64`.
- **Each pack a generic is given is its own instance** (§8.4). A value of `(..T)` may be
  moved, stored, dropped and spread, and crosses to another thread when the bounds say so.
  `[DECIDED — D-0121]`
