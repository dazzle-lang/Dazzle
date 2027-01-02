# 6. Value semantics: ownership, copy, move, drop

This section says what happens to a value as it is made, copied, moved and destroyed, and how
a reference is kept from outliving the memory it points into. It is the heart of the
language. Everything else is ordinary.

## 6.1 The three special members

A struct controls how its values are made, destroyed and copied through three special
members: its constructors, a `drop` and a `clone`. That is the complete list.

```dz
struct Buffer<T> {
    pub Buffer(capacity: u32) { ... }   // constructor: named after the struct, no return type
}

impl<T> Drop for Buffer<T> {            // destructor
    fn drop(&mut self) { ... }
}

impl<T: Clone> Clone for Buffer<T> {    // copy, for the instances it covers
    fn clone(&mut self, other: &Self) { ... }
}
```

**A constructor is a member of the struct**, since it is how a value comes to exist. A struct
may have several, told apart by their parameters (§7.2).

**`drop` and `clone` implement `std`'s `Drop` and `Clone` traits** (§7.6). They are
behaviour a type has, so a bound can ask for it: `T: Clone`. A struct has at most one of each.

**They are stricter than other implementations**, because they are part of the struct's
definition: they decide how every value of it is destroyed and copied. So each is written in
the struct's own module, and for the struct itself, every instance of it:
`impl<T> Drop for Buffer<T>`, never `impl Drop for Buffer<i32>`. `impl Drop`'s parameters
take no bounds, since a destructor cannot exist for some instances and not others, and have the
type's own, which every instance meets.

**Neither is called by name.** `drop` runs where §6.5 says, and `clone` runs on every
`a.clone()` (§6.3). (D-0031, D-0106)

There is no move constructor, no move assignment, no copy assignment, no default constructor
to write and no rule of five. The compiler makes everything else from these three: a move, an
assignment, and the copy of a struct with no `impl Clone` (§6.6).

## 6.2 Default initialisation

**Every value is always initialised.** There is no uninitialised memory in Dazzle: a binding
with a type and no value holds that type's default.

```dz
let f: File          // fully constructed, fields at their declared defaults
let n: i32           // 0
let p: ^Player       // null
let v: Vec3          // all fields at defaults: x, y and z are 0
```

**A field's default** is its `= expr` initialiser if it has one, and otherwise the zero value
of its type. Defaults are evaluated in declaration order. A function value has no zero value
(§5.4), so what holds one has no default unless the field declares its own, `= nothing`, or is
optional, `(fn())?`. (D-0180) An enum's is its variant that is 0, and one with no such variant
has no default either (§7.4). (D-0192) A reference has none either, so a view struct holding one has no
defaults: it is built by a literal or a constructor, which binds the reference first (§6.7).

**`let f: File` is legal only if `File` has a default where it is written**, as in C++
(`DZ0590`). (D-0115)

- A type with constructors needs one that can be called with no arguments and is visible
  there (§4). So a private constructor keeps `let x: T` out of other code, and so does having
  only constructors that take arguments.
- A type without constructors needs a default for each field: its declared one, or its
  type's, judged from the type that declares the field.
- An array or a tuple needs one for each element.
- An enum needs a variant that is 0 (§7.4).
- `Box`, `Rc` and `Weak` default to `null` (§14.5).

**A value built at its default, of a type with constructors, is built by the constructor that
takes no arguments.** `let x: T`, and a field written with no `= …`, run that constructor
with its parameters at their defaults, as `T()` would, and are placed where that call would
be (§14.6). So a field `items: List<u8>` means `items: List<u8> = List<u8>()`. A type without
constructors is built from its fields' defaults, as `T{}` would be, and a tuple or an array
from its parts', each built as a `let` of its type is: `let p: (String, [2]Counter)` runs
`Counter()` twice. So are a field of a type parameter, a variant's payload and what `resize`
adds to a list. (D-0115)

**A generic body is checked once**, so its `let x: T` is a demand on each instance: a type
argument with no default there is `DZ0590` at that `let`, naming the instance.

**A constructor gives every field a value.** At its top level, before any `return`, it must
assign each field that has no declared default and whose type has no default there, a field
of a type parameter included, and one inherited from a base with no constructor (`DZ0590`).
Until it has, nothing may read that field, and no method of `self` be called (`DZ0590`).

**A constructor's opening assignments build their fields.** Every field is built before the body runs,
but for those that the first statements assign, one after another in the order of the fields, each
from a literal, a parameter, or a call given those: that value is the field's first, and the field's
default never runs. So `renderer = Renderer(width)` as the first statement makes one `Renderer`, and after any other
statement it makes the default one first. It is so unless a later field's default runs code of the
program's, which would then run second; an empty `List` or `String` is none. (T-0263, T-1644)

This is why `clone` is safe to write: it always runs on a value at its defaults, so an early
`return` out of it leaves a valid empty value, not a half-built one. A field whose type has no
default has nothing to begin with, so a `clone` gives it a value as a constructor does: at its top
level, before any `return` and before anything reads it (`DZ0590`). (D-0276)

## 6.3 Plain data, and `clone`

Values are of two kinds. **Plain data** copies wherever it is used. Everything else moves, and
is copied only where the program writes `a.clone()`.

**A type is plain data** if it has no `drop`, no `own` field and no `impl Clone` of its own,
and every field is plain. The plain types are the numbers, `bool`, `char`, an enum, a pointer
`^T`, a reference, a `&str`, a slice, and a struct, tuple, array, optional or union of them,
such as a `Vec3`. A copy and a move of plain data are the same bytes, so a program cannot tell
them apart. A type parameter is never plain, whatever it is given, since a generic body means
one thing for every instance (§6.4).

**Every other type moves** when it is used by value (§6.4), and is copied only by
`a.clone()`. A type is **cloneable**, or `Clone`, when

- it is plain data, **or**
- an `impl Clone` applies to it: `impl<T: Clone> Clone for Buffer<T>` covers `Buffer<f32>`
  and not `Buffer<File>`, **or**
- it has no `drop` and no `own` field, and every field is cloneable: a struct of `String`s
  clones field by field.

Every cloneable type satisfies a `T: Clone` bound, whether or not it has an `impl Clone`.
`a.clone()` is a method of each, so it chains: `names[i].clone()`. Calling it on a value that
is not cloneable is `DZ0403`. A type that is not cloneable is **move-only**: it can be moved,
and never copied.

```dz error=DZ0403
struct File {
    handle: own ^u64
}

impl Drop for File {
    fn drop(&mut self) {}
}

on start() {
    let f = File{}
    let f2 = f              // moves: `f` is gone
    let f3 = f2.clone()     // error[DZ0403]: `File` cannot be cloned
}
```

The help that comes with the error says why: `File` has a `drop`, so a copy of it would
release the same resource twice. Move the value instead, or give `File` an `impl Clone`.

**A binding never copies a value that is not plain.** `for s in names` over a
`List<String>` and `case Circle(c)` would each be a copy, which is `DZ0403`, and `if let s =
self.name` would move the field out from behind a reference, `DZ0402`. Refer to the value with `&s` instead, and write `s.clone()` where a copy is wanted.
A loop over an array the function owns is the exception: it moves the elements out (§6.4). (D-0106)

**`own` on a field is what makes a type move-only.** It is not a comment: it declares that the
struct is responsible for a resource, which makes the whole struct move-only.

**`own` describes the struct, not the pointer.** An `own ^T` value is one pointer. Reading
one, to compare it with `null`, to dereference it or to hand it to a release function, copies
a pointer and nothing else. What is move-only is the struct that declares the field, because
that is the thing with a `drop` to run. Otherwise `if handle != null` inside `File`'s `drop`
would move out of `self`.

**An `own` field takes only a pointer nothing else owns.** Its `drop` frees what it holds, so
a pointer stored in two owners is freed twice. With no `unsafe`, an `own ^T` field takes
`null`, the result of a C function its recipe lists in `owns` (a create function, or
`malloc`: §15.1), or another `own` handed over by `take(&mut …)` or `replace(&mut …, …)`,
which leave the place they took it from empty. Anything else stored into one, a copy of
another owner's pointer or a getter's result its library still owns, needs `unsafe`
(`DZ0528`): that is where the program takes ownership on its own word, as Rust's
`Box::from_raw` does. A pointer that is not the program's to free is kept as a plain `^T`,
which has no `drop`. The other way is free: an `own ^T` satisfies a `^T`, so `own` narrows
nothing where the pointer is used. (T-0616)

```dz error=DZ0528
struct Buffer {
    pub data: own ^mut u8 = null
}

impl Drop for Buffer {
    fn drop(&mut self) {}
}

on start() {
    let a = Buffer{}
    let b = Buffer{ data: a.data }   // error[DZ0528]: `a` owns this pointer too
}
```

## 6.4 Move semantics

**A value that is not plain data moves when it is used by value**: bound by `let`, assigned,
passed to a parameter, returned, or put in a literal or a container. Nothing is written for
it, and there is one way a value moves. Afterwards the source is **moved-from**, and the
compiler tracks that with flow analysis. A use after a move is `DZ0401`, and its fix writes
`.clone()` where the value moved:

```dz error=DZ0401
on start() {
    let a = String("hello")
    let b = a
    println!("{}", a.len())   // error[DZ0401]: `a` was moved on line 3 and cannot be used
}                             //   fix: `let b = a.clone()`
```

The analysis is flow-sensitive and follows branches:

```dz error=DZ0401
fn consume(s: String) {
    println!("{}", s)
}

on start() {
    let s = String("x")
    if s.len() > 0 {
        consume(s)
    }
    println!("{}", s)           // error[DZ0401]: `s` is moved on some paths reaching here
}
```

**What is not used by value is not moved**: a method's receiver, the operand of `&`, the base
of a `.` or an index, a comparison's operands, and a formatting macro's arguments. A loop over
an array the function owns, binding each element by value, moves the elements out when they
are not plain: `for r in rs` consumes `rs`, and a later use of `rs` is `DZ0401`. A loop over
an iterator moves the iterator into the loop. (D-0106)

**A moved-from value is reset**, not left in some unspecified state as in C++:

- a field whose default is a constant goes back to it;
- a field whose default runs code, such as `= Counted()`, `= String("text")` or a type with a
  zero-argument constructor, is left **empty** instead: numbers zero, pointers null, an
  optional `none`, and a struct's fields by this same rule;
- a union whose default runs code keeps its variant, with its payload emptied.

**A move runs none of the program's code**, and costs a few stores. (D-0116)

**A moved-from value is never dropped** (§6.5). Its `drop` ran for the value it held, which
now lives elsewhere and is dropped there, once. So a guard with no fields, a counter, or a
handle whose reset value is a real one runs its `drop` once, as Rust's and Swift's do. A
value moved on some paths and not on others is dropped only where it was not, which the
compiler keeps track of. (T-0618)

**A local a function returns is handed to the caller**, like any other value used by value,
and is not dropped as the function ends. This holds in every shape of function and on every C
compiler. (T-0618)

**A field moves out of a value only if its type has no `drop` of its own** (`DZ0440`). That
`drop` gets the whole value, so it cannot be given one missing a part. Take the field with
`take(&mut s.log)`, which leaves its defaults in its place, or `replace(&mut s.log, value)`.
A struct with no `drop` lets its fields move out one by one: each is then dropped on its
own, and the moved one is not. (T-0618)

```dz error=DZ0440
struct Log {
    pub id: i32
}

impl Drop for Log {
    fn drop(&mut self) {}
}

struct Session {
    pub log: Log
}

impl Drop for Session {
    fn drop(&mut self) {}
}

on start() {
    let s = Session{ log: Log{ id: 1 } }
    let kept = s.log            // error[DZ0440]: `Session`'s `drop` needs this field
}
```

**A generic body always moves a `T`**, since `T` may not be plain. `let b = a` in a
`Buffer<T>` moves `a` for `Buffer<i32>` as for `Buffer<File>`, and the body writes
`a.clone()`, under `T: Clone`, to keep it. One rule for every instance is what keeps a generic
body honest. (D-0033, D-0106)

**A move needs a place the function owns.** A move resets its source, and a function has no
right to reset what is behind a `&` or a `^`, a `static`, or an array element. So reading a
`String` by value through `p^`, through a reference's field or out of `xs[i]` is `DZ0402`,
whose fix writes `.clone()`. A local, a by-value parameter, and a field of either are fine,
and a field moved out of a local is tracked field by field.

**A moved value is given back whole.** `x = …` makes `x` usable again after it moved, and
`x.name = …` does so for a field that moved. A field of an `x` that is gone cannot be assigned
(`DZ0401`): the other fields would still be missing.

**`take` and `replace` move out of a place behind `&mut`.** `std`'s `take(&mut x)` hands back
the value `x` holds and leaves `x` at its defaults, as a moved-from local is left.
`replace(&mut x, v)` hands it back and puts `v` in its place. A level put away is
`kept.push(take(&mut level))`, not a copy of it. Each says `kills x` in its signature, so a
reference into the old value ends with the call (§6.7). `take` needs `x`'s type to have a
default where it is called (§6.2; `DZ0590` at the call), and `replace` does not. They are
Rust's `mem::take` and `mem::replace`.

What `take` leaves is built in `x`'s own home (§14.6, D-0097). A list in a region is emptied
there, and grows there again, as an event queue taken and refilled every frame does. (D-0141)

**`move(x)` is an error** (`DZ0423`): a value moves without it, and the fix removes the call.
`move` stays a reserved word. (D-0106)

**A move hands on ownership, not memory.** The value's memory stays in its **home**, the
region or heap the compiler placed it in (§14.6), so `let b = a` steals a pointer however much
`a` owns. Ownership may therefore move only to an owner whose home dies no later than the
value's. Inside one function, the compiler sees every move, and places the value at its
birth in a home that outlives everywhere it goes. Across a call, the signature says where
ownership goes, with `sends` and `in x@home` (§6.7). A move never copies by itself, and
nothing about it is decided at run time. (D-0097)

**The same flow analysis checks use before assignment** where default initialisation does
not apply. A `let` with no type and no initialiser is rejected outright, and a partly moved
struct is tracked field by field. It also checks **definite return**: a function that
promises a value must produce one on every path. An exhaustive `switch` counts as returning
if every arm does, since §10.3 has already proved there is no other path.

**What is not checked here** is whether a `^T` made in `unsafe` dangles. Whether a `&T` is
used after a call moved or freed what it points at *is* checked, by ties (§6.7). Ties are a
light lifetime system: a tie belongs to a type, and is never a generic parameter of it. (D-0091)

## 6.5 Drop

A type's `drop` runs deterministically, at these points:

- at the end of the enclosing scope, in **reverse declaration order**;
- when a value is overwritten by assignment, once the new one is in its place, so a `drop` that
  reaches the place finds the new value (D-0179);
- when the value's owner is dropped, its fields in reverse declaration order.

**However a scope is left, the order is the same**: the last made goes first. A `return`, a `break`, a
`continue` or an `or return` inside `if let &x = make() { … }` drops the branch's locals, then what
`make()` gave, and then the locals around. So a local whose `drop` reads `x` finds it there. (T-1091)

It never runs on a moved-from value, a returned local included, nor on a field moved out of
its owner (§6.4). (T-0618)

**`let _ = x` ends a value at once**: it moves out of `x` and into nothing, which drops it there.
A block of its own ends one too, `{ let lock = … }`, so there is no function for it. (T-1121)

**`defer { ... }` runs a block at scope exit**, for what RAII does not cover
(`defer profiler::end_zone()`). A scope's drops and its `defer`s run together, in reverse
order of declaration. So a `defer` runs after the drops of the locals declared after it and
before those of the locals declared before it, and every local it can name is still alive.

```dz
struct Loud {
    pub name: String
}

impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop {}", name)
    }
}

on start() {
    let l = Loud{ name: String("first") }
    defer { println!("defer sees {}", l.name) }
    let m = Loud{ name: String("second") }
    // at the scope's end: drop second, defer sees first, drop first
}
```

**A temporary is dropped at the end of its statement.** A temporary is a value that a call or
a literal makes and nothing binds, such as the `String` in `String(name).as_cstr()`. (`&make()`
written out is the exception, and so are `&make().x` and a slice of an array `make()[0..2]`:
they live to the end of the block, §14.2, or in a `while` condition until it runs again.) A view into a
temporary, a `&str`, `&cstr`, slice, reference or pointer taken from it through a method, an
`as` (§10.6), a field, an index or a slice, may be handed to a call in the same statement, which finishes
first. **Keeping one is `DZ0407`**, whether by `let`, by assignment or by `return`. Bind the
owner first, `let owned = String(name)`, and take the view from it. However else a view of one
gets out, through a call's result, an `or`, a tuple, a container or an `if let`, using it once the
statement is over is `DZ0413`, as for a view of anything that has died (§6.7). (D-0081)

What a branch makes ends with the branch: a temporary in a block's value, on the right of `or`,
`&&` or `||`, or in a `while` condition is dropped as that is done, before what is around it goes
on, so its value may not be a view of one: `show(name or make().as_str())` is `DZ0413`. A
view struct with a `drop` may read what it views then, so the statement that makes one ends none of
that after it: `Says{ text: t.as_str() }.len() + grow(&mut t)` is `DZ0413` (§6.7). A
temporary with no drop, `pair()` in `let x = pair().first()`, has only its storage to lose, and
lasts to the end of its block.

**A type with an `own` field and no `drop` is an error** (`DZ0412`): it owns a resource and
never releases it. (D-0004)

```
error[DZ0412]: `File` owns a resource but never releases it
  --> src/io/file.dz:2:5
   |
 2 |     handle: own ^u64
   |     ^^^^^^^^^^^^^^^^ this field is marked `own`
   |
   = help: add an `impl Drop for File` that releases `handle`, or remove `own` if File
           does not own this pointer
```

## 6.6 How this lowers to C

The C backend (§16) writes out everything above as ordinary C. Every drop, move, reset and
copy is an explicit statement or a call of a function made for the type, so these rules are
kept by the code Dazzle writes, not by the C compiler. A debugger or a profiler sees plain C
functions, mapped back to Dazzle lines (§16.3). In the table, `Buffer` is a struct of module
`game`, named as §16.2 says.

| Dazzle | Generated C |
|---|---|
| a struct | a C struct of its fields, a base's first (§7.3); one with `virtual` methods also holds a pointer to its type's table |
| `Buffer(cap)` | `game_Buffer game_Buffer__new0(uint32_t cap, …)`: it starts from the struct with each field at its default, but for the fields its opening assignments build and those its base's constructor does (§7.3), runs the body on it and returns it. A type that holds memory takes one more parameter, the placement the value is built in (§14.6) |
| a method, of the struct or of any `impl` | a function taking the receiver by pointer first: `game_Buffer__len(game_Buffer* self)`, `game_Vec2__Mul_f32__mul(game_Vec2* self, float rhs)` |
| `impl Drop`'s `drop` | `void game_Buffer__drop(game_Buffer* self)`, called only from the type's drop function, `dz_drop__game_Buffer` |
| dropping a value | a call of its drop function: the type's own `drop`, then its fields, last declared first, then each base's `drop` and fields, nearest base first; an array's elements last to first; a union's or an optional's payload by its tag |
| `impl Clone`'s `clone` | `void game_Buffer__copy(game_Buffer* self, game_Buffer* other, …)`; `a.clone()` builds a value at its defaults and runs it on that value, in the placement the copy is built in |
| `a.clone()` of a type with no `impl Clone` | a function that copies field by field, cloning each field that is not plain; of plain data, a C struct assignment |
| plain data used by value | a C struct assignment, nothing more |
| a move | a C struct assignment that takes the bytes, then a reset of the source: all zero (`memset`), or the type's reset function where a default is a constant or a table pointer must stay (§6.4) |
| `b = v`, for a `b` with a drop | `v` into a temporary, `b` into another, the store, then the drop of what `b` was. Where that drop runs only `std`'s code, which nothing can tell, it is dropped where it is, before the store. `b = a.clone()` is the same, so assigning a value to itself needs no guard. A `b` a move may have taken is dropped only if its flag says it is there, and the flag is set again |
| the end of a scope | a call of each local's drop function, last declared first, with the scope's `defer`s among them, each under its flag where a move may have taken it; `return`, `break` and `continue` drop every scope they leave |
| a temporary | a named C local, dropped at the end of its statement |
| a move-only type | no copy function: nothing in the program copies one |

**A drop is flagged only where a move is.** A local that a move takes on some path, whole
or a field of it, has a `bool` beside it for each part moved, set where it is declared and
cleared by the move, and its drop at the end of the scope, or before it is assigned again,
runs only on what is still there: a part moved out is left out of it, the rest dropped in
the usual order. Where the move is not conditional, the C compiler folds the flag away. A
local returned is not dropped, and may be built directly in its caller's place.

**Where nothing could see it, a reset or a drop may be left out.** `std`'s drops free nothing
and say nothing on a reset value. So a value whose drop runs only `std`'s code needs no flag:
it is reset by the move and dropped at the end of its scope, and where nothing reads it in
between, the compiler skips the reset and the drop.

**A large result is built in its caller's place.** A function returning a large value, or a
fallible one (§9), takes a pointer to where its caller keeps the result and writes it there.

**A container may move its elements as bytes.** A type Dazzle defines is relocatable (§5.5,
§14.3), so `List` grows, shifts and appends with `realloc`, `memmove` and `memcpy`. No
moved-from element is left behind, so no `drop` runs for one.

**A polymorphic struct is dropped through its table.** `drop` is virtual as soon as a type or
one of its bases has a `virtual` method (§7.3), so a value destroyed through a base runs the
drop of what it was made as.

**A panic ends the program** (§9.8). The C has no unwinding, so no `drop` ever runs at a point
the program did not reach in order.

**The checker is the only guard against a copy.** C copies any struct by assignment, so the
generated C cannot refuse to copy a move-only value: §6.3 and §6.4 are what refuse it, before
any C is written.

**The C compiler may assume nothing about aliasing.** The generated C writes no `restrict`
and is compiled with `-fno-strict-aliasing` (§16.5). So a `&mut` and a `&` to the same `i32`,
which Dazzle allows (§6.7), are defined in C too.

## 6.7 Ties and `kills` clauses

A reference must never be used after the memory it points into has moved or been freed.
Ownership (§6.4) already rules out a use after a move. **Ties** rule out the other half: a
reference into storage that a call has since grown, shrunk or replaced. (D-0091)

```dz error=DZ0413
on start() {
    let mut counts = HashMap<String, i32>()
    let n = counts.get_or_insert(String("a"), 0)
    counts.insert(String("b"), 1)   // may grow the table
    n += 1                          // error[DZ0413]: `insert` kills `counts@items`, and `n` points into it
}
```

The rules below say where each reference points (its tie), what each function may end (its
`kills` clause), and which views a call ends. A **view** is a reference, a pointer, a slice, a
`&str`, or a value that holds one, such as an iterator.

### Ties

**A tie** is a span during which some memory is valid, written `@name`. A struct declares its
ties among its members, `tie @name = path, …`, saying what memory of its own each one stands
for. The paths start at the struct's fields, private ones included: a tie is a public name
for private memory, so a signature can mention it without exposing a field (§4).

- A path ending at a pointer field names the memory the pointer owns.
- A path ending anywhere else names everything there.
- A tie naming plain data, numbers or an array of them, names those bytes themselves, inside
  the value: a short `String`'s text.

```dz
pub struct List<T> {
    m_data: own ^mut T = null
    ...
    tie @items = m_data        // the array of elements
    tie [*] = m_data[*]        // the elements in it
}
pub struct String {
    m_store: [2]usize = [0, 0]   // short text in place, or where long text is
    ...
    tie @text = m_store
}
pub struct HashSet<T> {
    m_map: HashMap<T, bool>
    tie @items = m_map@items   // another type's tie
    tie [*] = m_map[*]
}
```

**A tie belongs to the type, not to whoever uses it.** It is not a generic parameter, and
every `List` has its own. A struct declares each tie once (`DZ0567` otherwise), and a base's
ties are its derived types' too.

**A tie may stand for several places**, listed together. A `HashMap` keeps its hashes, keys and
values in three arrays that grow as one, so `tie @items = m_hashes, m_keys, m_values`. A
`SlotMap` keeps three lists that change together, so `tie @items = m_values@items,
m_slot_of@items, m_slots@items`. A path naming the tie names all of them, and they live and
die together: a kill through any one ends a view into another, and a clause naming the tie
says no more than a body that kills only one of them. A path goes on past such a tie only
where every place under it has the same type.

**`tie [*]` says where the elements are**: the memory `[*]` names (below), for a type with an
`Index` or an `Iterable` implementation. Inside `List`, the elements are `m_data[i]`, behind a
pointer. `tie [*] = m_data[*]` is what makes `&m_data[i]` a view in `self@items` whose
element is `self[*]`, so growing the array ends the view and leaves what the element owns
alone.

- `[*]` on a pointer field names the array it points at.
- `[*]` on a pointer parameter whose target has no elements names the value it points at: a
  function destroying it says `fn free(state: ^mut State) kills state[*]`. On a reference,
  `[*]` names only elements.
- A type that declares no `tie [*]` still has `[*]` in its signatures; only its own body
  cannot follow its elements.

### Tie paths

**A tie path** names memory. It starts at a parameter, `self` or a static, then goes through
fields visible wherever the function is, declared ties, and `[*]` for any element. In a
`kills`, a path that ends without a tie means every tie under it. In a result's `in`, it
means the place's own bytes (below).

| Path | What it names |
|---|---|
| `list@items` | the array: what `&list[i]` points into |
| `list[*]@text` | the text of any element of a `List<String>`: what `list[i].as_str()` points into |
| `list[*]` | everything every element owns |
| `list` | everything the list owns |

**A view inside an element dies with the array**, though `list@items` and `list[*]@text` are
separate places. What a path reaches from an element through no pointer is in the element's
own bytes, which move when the array does. A `String` keeps short text in place
(§14.2), so `list[i].as_str()` dies when the list grows, sorts or swaps, as `&list[i].name`
does, and so does a method's reference into an element, `list[i].left_of()`. What an element
owns behind a pointer stays where it is: a view into one inner list of a `List<List<i32>>`
survives pushing another.

**`[*]` names the elements of what a `for` can walk**: an array, a slice, or a type with an
`Index<usize>` or an `Iterable` implementation. (D-0137)

- Through `Index` the elements have a type, so a path can go on into them (`list[*]@text`).
- A type that can only be iterated, a `SlotMap` or a `HashMap`, is named whole at `[*]`, keys
  and all. A path that goes on past it goes into the part of an entry that can change: the
  type of the last place its `tie [*]` lists, which for a map is its values,
  `world.actors[*].mind` or `by_id[*].effects@items`. So a call that changes one part of an
  entity leaves a caller's view into another alive, whichever container holds the entities.
- A `HashSet`'s entries are keys, which nothing changes in place, so a path stops at them. It
  stops in the same way at a tie standing for a pointer field, which names that memory whole.

### Where a reference points: `in`

**Every reference carries a tie**, known where it is made: `&mut world.enemies[i]` is in
`world.enemies@items`. The exception is a `const &str`, which points into static storage that
nothing kills (§5.3). A reference parameter may say where it points, which is then checked
inside the function: `e: &mut Enemy in world`.

**So does every reference a function returns.** The signature says where it points with `in`:
`pub fn first(&self) -> (&T)? in self@items`. A result that may be in any of several places
names them in parentheses, and a kill of any one ends it:

```dz
fn longer(a: &str, b: &str) -> &str in (a, b) { … }
```

**A place an `in` names is that place's own bytes**: the value, with its fields held inline,
but not what it owns behind a pointer, which a path goes on to name
(`in w.hero.pack@items`). A `kills` path, by contrast, is the place and everything under it,
since killing a place destroys what it owns. A view is ended by a kill of its place, or of
anything holding it, and not by a kill strictly inside it. So a change made through a result
does not end it:

```dz error=DZ0413
struct Actor {
    pub hp: i32
    pub pack: List<i32>
}

struct World {
    pub hero: Actor
}

fn hero_of(w: &mut World) -> &mut Actor in w.hero {
    return &mut w.hero
}

on start() {
    let mut w = World{}
    let h = hero_of(&mut w)
    h.pack.push(5)          // kills `w.hero.pack@items`: the array, not the `Actor` `h` is
    h.hp = 3                // fine
    let first = &h.pack[0]
    h.pack.push(1)
    println!("{}", first)   // error[DZ0413]: it was in the array that moved
}
```

**The body is held to its `in`** (`DZ0414`). It may not return anything the place owns behind
a pointer, nor anything in a part of it whose bytes change when that part is killed: a union's
payload, or a short `String`'s text, `@text`. Such a result says the deeper place instead,
`in w.hero.pack@items` or `in w.hero.name@text`.

- A result of another type than the place it is in, `-> &mut Actor in w`, is somewhere in the
  place's own bytes. Its caller cannot tell where, so takes it as anywhere under the place, as
  `@*` says. Naming the place itself, `in w.hero`, makes it exact.
- A path ending in a tie is the memory that tie names, whatever the type: `-> &str in s@text`
  is in the text, and `-> &mut T in self@[T]` in `T`'s part.
- A place reached through a view, a parameter `s: &str` or a field `m_text: &str` that a `tie`
  names, is what the view points at, as a parameter `w: &mut World` is the `World`.

See D-0155.

**`@*` is anywhere under a place, what it owns included**: `-> &T in self@*`; of a view struct, which
stands for what it views, it is anywhere in that (below). It is for a
result that may be anywhere: a trait method's or a function type's, which have no body to say
more, or a `pub` function's that keeps room to change, as a wide `kills` does. A change made
through such a result is a change anywhere under the place, so it ends every other view into
it. After a tie, `in self@all@*`, it is anywhere under what the tie names, whatever the types of
its fields. `@*` ends a result's `in` and is written nowhere else (`DZ0914`): a `kills` already
names everything a place owns.

**Every result that points says `in`** (`DZ0439` without). Its places are under the function's
**view inputs**: its reference, pointer, slice and `&str` parameters, and `self`. `dz fix`
writes the narrowest clause the body's returns give: `in w.hero` for `return &mut w.hero`,
`in w.hero.pack@items` for `return &w.hero.pack[0]`, `in (w.hero, w.villain)` for a body
returning from both, and the parameter itself for four places under it. A method with no body
has no returns to read, and a `virtual` one or a trait's default is shared by everything that
overrides it, so those get `in self@*`. (D-0155)

- With more than one view input and no `in`, the error is `DZ0570`, which names them.
- With no view input, a reference, slice or `&str` result points into nothing the caller can
  see die (`DZ0571`). Text that never dies is a `const &str` instead.
- A function type says it too (below).
- An `extern fn`, which is C's and whose signature the importer writes, may leave `in` out.
  Its result is then anywhere in its one view input. (D-0155)

```dz
fn strip_prefix(&self, prefix: &str) -> (&str)? in self   // `prefix` is an input too
fn title() -> const &str                                   // `-> &str` is DZ0571
```

**A result that holds a view says `in` too**: a struct (an iterator such as `iter()`'s
`SliceIter`), a tuple or an optional with a view inside, other than behind a pointer field.
So `let it = xs.iter()`, then `xs.push(1)`, then a use of `it` is a use after a kill, and so is
a use of a half of `s.split_once("=")` after `s` changes. Three kinds of result hold no view
the check follows:

- one that holds a view only through a type parameter: `pop(&mut self) -> T?` hands back the
  element, whose views point wherever they did, not into the list, though its memory is the
  list's (`in self@home`, below);
- a raw pointer or `^cstr` with no input, which may own what it points at;
- an `extern fn`'s with no input, which is C's memory.

### `kills` clauses

**A `kills` clause** says which ties a function may end. It is written after the return type:

```dz
pub fn push(&mut self, v: T) kills self@items
pub fn clear(&mut self) kills self@items, self[*]
pub fn len(&self) -> usize                              // no clause: kills nothing
pub fn spawn(world: &mut World, e: Enemy) kills world.spawned@items
fn rebuild(world: &mut World) kills world               // anything reachable from `world`
```

- **No clause means the function kills nothing, and a clause is the most the body may kill.**
  The compiler works out what each body kills, through what it assigns, moves and drops and
  the clauses of what it calls, and holds the clause to it: a kill the clause leaves out is
  `DZ0415`, where the kill happens. The clause may say more than the body does, a path the
  body never kills or one wider than what dies, and a caller is held to what it says. (D-0135)

  ```dz
  struct World { pub enemies: List<i32> }
  fn fill(xs: &mut List<i32>) {
      xs.push(1)             // error[DZ0415]: `push` kills `xs@items`, and `fill` has no `kills xs@items`
  }
  fn look(xs: &mut List<i32>) kills xs@items {
      println!("{}", xs.len())   // fine: a caller's references into `xs` end at the call
  }
  fn reset(w: &mut World) kills w {
      w.enemies.clear()      // fine: `w` covers `w.enemies@items, w.enemies[*]`
  }
  ```

  So a `pub` function may promise room to grow, `kills world`, and a change inside it that
  stays within the promise changes no signature, its own or a caller's. Every function says
  its clause, private ones included, so a signature always tells what a call can invalidate,
  and a change to a body never breaks a caller elsewhere without the signature changing too.
  A kill left out is reported with the clause the body needs, what is written kept and the
  kill added, which `dz fix` writes and the editor offers as a fix. The editor also shows the
  clause a body needs while it is being written, and what a body kills beside a clause that
  says more.

  **What `dz fix` writes.** The paths that say exactly what dies, while there are fewer than
  four under one parameter. From four, it writes the parameter itself, `kills self`, whether
  or not they are everything it owns: a long clause says "most of the world" at length, and
  every field its type gains changes it, and each caller's that lists the same paths. A
  function used as a value keeps its exact clause, since the function type it is stored in
  may allow no more. A clause that already lists four paths is added to as it stands.

  **A caller that needs less killed** is told where its reference dies. When the call's clause
  says more than its body kills, and what the body kills leaves the reference alone, the error
  names the narrower clause to write on that function, and on those it calls that say more
  than they kill too, and the editor offers the edit. `dz fix` makes it only to clauses it
  wrote itself in the same run: one its author wrote is a promise, and is left. (D-0142)
- **A view's memory is the caller's, however the view is held.** What a clause names through a
  view struct's field is ended in what the field views: `kills w.items[*].points@items` ends
  the caller's list, which its other views point into. Through a view taken by value, no
  clause can name anything (`DZ0564`), so a body may end nothing through one, neither by a
  copy of it nor from an optional (`DZ0415`): take it as `&mut`, `w: &mut Write`, and say what
  dies. The same holds of what the `&mut`s in a `&[1]&mut List<i32>`, a `&[]&mut T` or a
  `&List<&mut T>` refer to: take the `&mut` itself. In a `&mut []&mut List<i32>`, `ps[*]`
  is the lists, not the array's own bytes, and in a `&mut List<&mut List<i32>>`, `t@items` is the
  memory of the list and of the lists it refers to. Moving or dropping the view itself, and its own fields, are the function's own
  business. (D-0126)

  **A clause that stops at a view struct says it may be written over**, `w = by` or `w.at = none`, and
  that ends nothing its fields refer to. What is ended behind a `&mut` in a field is said by a path
  through that field, whatever keeps the `&mut` there, an optional, a list or an array:

  ```dz error=DZ0415
  view struct Maybe { pub at: (&mut List<i32>)? }

  fn emptied(w: &mut Maybe) kills w { w.at = none }                                  // fine
  fn grown(w: &mut Maybe) kills w.at { if let &mut l = w.at { l.reserve(1000) } }    // fine
  fn hidden(w: &mut Maybe) kills w { if let &mut l = w.at { l.reserve(1000) } }      // error[DZ0415]
  ```

  **Any other clause ends all that is under the path it names**, through every `&mut` and slice on the way and below: `kills x`, `x`
  a `&mut List<&mut []List<i32>>`, ends the lists that the slices in `x` are of, and what those lists own, wherever the caller keeps
  them. A slice owns nothing, so `kills xs` of one names no memory, and `kills xs[*]` is what its elements own.

  Where a caller cannot see which body runs, through a trait, a base's `virtual` method or a function type, a
  clause that names the view struct whole is taken to end what its fields refer to as well.

  So a view struct's `drop` ends nothing that a `&mut` in it refers to (`DZ0415`): it takes no
  `kills`, and whoever drops the value is told nothing. It may write there what owns no memory, and
  read. What takes the list's memory away is a method that says so, which the program calls:

  ```dz error=DZ0415
  view struct Undo {
      pub list: &mut List<i32>
      pub len:  usize
      pub fn undo(&mut self) kills self.list { list.truncate(len) }    // fine: a caller sees it
  }

  impl Drop for Undo {
      fn drop(&mut self) { list.truncate(len) }                        // error[DZ0415]
  }

  on start() {}
  ```
- **A constructor says it too**, after its parameters and any base initialiser, where a
  function's return type would be: `Registry(all: &mut List<i32>) kills all@items { … }`.
  What it builds is not yet anyone's, so it names only what its parameters reach.
- **A default kills no static** (`DZ0442`): a field's, a payload's or a parameter's, nor does a
  constructor that can be called with no arguments, which is its type's default (§6.2). A default
  runs where a value is made or an argument is left out, by `let x: T` in a generic function and
  by `resize` too, and no signature says so, so a caller could not be told that its references
  into the static end there. A `drop` is held to the same (`DZ0415`). Do it in a function, or in
  a constructor that takes an argument, whose clause its callers see. (D-0270)

  ```dz error=DZ0442
  #[thread_local]
  static NAMES: List<String> = List<String>()

  fn next_id() -> i32 kills NAMES@items, NAMES[*] {
      NAMES.clear()
      return 1
  }

  struct Unit {
      pub id: i32 = next_id()          // error[DZ0442]: a default kills `NAMES@items`
  }
  ```
- **Where there is no body to hold it to, the clause is a promise only**: on a trait method
  with no default, an `extern fn`, or a function type. An implementation's own clause is held
  to its body, as anywhere, and may name no more than the trait's. So may its result's `in`,
  which with none written is in its one view input (`DZ0573` otherwise). A call through the
  trait reads only the trait's clause, so `kills self@items` under a trait's `kills self`, or
  `in self@items` under a trait's elided `self`, is fine, and the reverse is not.
- **An override is held to the method it overrides** the same way (§7.3). A call through a
  `&Base` is compiled against the base's declaration, clauses and all, whichever body it
  reaches. So an `override` may kill no more than the base's `kills` says, and its result may
  point into no more than the base's `in` (`DZ0909` otherwise), whether or not the base's
  method has a body: a `virtual fn` that kills nothing may still say `kills self` for its
  overrides (D-0135). An override may promise less, and a call on the derived type itself
  reads its own clause:

  ```dz
  pub struct Shelf {
      pub books: List<i32>
      pub notes: List<i32>

      pub virtual fn file(&mut self) kills self.books@items {}
  }

  pub struct Bookcase : Shelf {
      pub override fn file(&mut self) kills self.notes@items {   // error[DZ0909]
          notes.push(1)
      }
  }
  ```

  `Shelf::file` promises that `notes` survives, so a caller holding `&s.notes[0]` across
  `s.file()` is accepted, and a `Bookcase` there would free what it reads.
- **A clause names only what is visible wherever the function is.** A private method may name
  a private field (`kills self.m_things@items`); a `pub` one names a tie the struct declares
  for it (`tie @things = m_things@items`, then `kills self@things`).
- **A path may start at a static** (§7.7), named as an expression names it: `SCORES`, or
  `world::SCORES` from another module. A static is one place for the whole program, so its
  kills are no caller's own: every caller names them in its clause too, up to an entry point
  (`on start`, a `#[test]` or a `#[bench]`), which needs no clause for them because nothing called
  it. A function's clause names only a static every caller can see, so a `pub` function's
  names a `pub` static (`DZ0563`). The handler of a library's event (§3.1) names them as well, whether
  `pub` or not: a call that runs the program's handlers kills what their clauses name of statics.
  A result tied to one says so with `in`:
  `fn first() -> &i32 in SCORES.list@items`. A kill of a static inside `unsafe` is vouched for
  there, and is no kill a clause must name. (D-0094) The function given to `spawn` (§22.11) is an
  entry point too, for the kills of `#[thread_local]` statics alone: they are the new thread's own,
  and nothing outside it refers to them. (D-0275)
- **A trait method's clause is the most an implementation may kill**, and a function type's is
  the most a function stored in it may. A function type names its parameters when its clause
  does: `fn(world: &mut World) kills world`. There, more than one path is parenthesised,
  `kills (w.a@items, w.b@items)`, since a comma after a bare path would begin the next
  parameter of whatever the type is written in.
- **A function fits a function type whose clause covers its own**: every path the function's
  clause names is one the type names, or under one, parameter by position. A function type
  with no clause promises to kill nothing, so only a function that kills nothing fits it
  (`DZ0568` otherwise). A call through a value of the type kills what the type's clause names,
  at the call's arguments:

  ```dz
  struct Ledger { pub lines: List<i32> }
  fn spend(l: &mut Ledger) kills l.lines { l.lines.push(1) }
  fn run(f: fn(l: &mut Ledger), l: &mut Ledger) { f(l) }
  fn run_spending(f: fn(l: &mut Ledger) kills l.lines, l: &mut Ledger) kills l.lines { f(l) }
  fn pay(l: &mut Ledger) kills l.lines {
      run(spend, l)                       // error[DZ0568]: `spend` kills `l.lines`; the type, nothing
      run_spending(spend, l)              // fine: the type's clause covers `spend`'s
  }
  ```

  The clause is not part of the type's identity: two function types that differ only in it
  are one type. A pointer to a C function has no clause, and fits only a type with no `&mut`
  or `^mut` parameter, which can kill nothing. The other way, where C is given a function to
  call (§15.2), one that kills a static is `DZ0568`: no call into C says that it does.
- **What holds a function type does not drop its clauses.** A value fits a wider clause only
  where it is copied or read. Inside a generic argument, behind a `&mut` or `^mut`,
  and in a trait method's or an override's parameters and result, the clauses must say the
  same on both sides, `#[main_thread]` (§22.5) and `lends` (§22.12) included. So a
  `List<fn(l: &mut Ledger) kills l.lines>` is not a `List<fn(l: &mut Ledger)>`, whose reader
  would call `spend` as killing nothing. Of two branches, or two elements of an array literal,
  the one the other fits gives the type.
- **A function type says where its result points**, as a declaration does: with `in` after the
  result, naming its parameters, `fn(a: &Enemy, b: &Enemy) -> &Enemy in (a, b)`. With one
  view input and no `in` the error is `DZ0439`, and `dz fix` writes `in a@*`, anywhere in it,
  since the type has no body to say less. Several view inputs and no `in` is `DZ0570`, and a
  view from none is `DZ0571`, as for a declaration. This holds wherever a function type is
  written: a parameter, a result, a field, a binding's type. (D-0155) A call
  through a value of the type gives a result tied as the type says. A function fits only a
  type whose `in` covers its own, parameter by position (`DZ0572` otherwise):
  `first(a, b) -> &T in a` fits `-> &T in (a, b)`, and not the other way round. An `in` after
  a function type's result belongs to the type, never to a parameter holding it.
- **A call with no clause to read**, a C or C++ function or a pointer from C, kills
  everything reachable through its `&mut` and `^mut` arguments.

### What kills what

- **Moving or dropping a place kills every tie under it**, inline storage included.
- **Writing a place kills what the old value owned, and its payload.** Assigning over a value
  ends every view into memory it owned, a `String`'s text or a `List`'s array. For a tagged
  union or an optional, it also ends every reference into its payload, since the variant may
  change, and so for a C union with a tag and its members (§15.2). A plain value is overwritten where it is, so a reference into it stays valid, as it
  does after `p.x += 1`:

  ```dz
  let x = &body.at.x
  body.at = Vec2{ x: 1, y: 2 }        // fine: `x` still points at `body.at.x`; kills nothing
  let s = body.name.as_str()
  body.name = String("new")           // kills `body.name`: the old text is freed
  ```

  **Writing the payload itself leaves the reference it is written through**, since the union
  or optional holds what it held: after `if let &mut p = o`, `p = fresh()` and
  `replace(&mut p, fresh())` leave `p` valid, and `o = none` ends it. A reference into a payload
  further in, of the old `p`, ends, as does a view of what the old payload owned.

  A clause reaches as far as a write does. A function given `&mut w` can free what `w` owns or
  change its payloads, but cannot move `w`, so `kills w` leaves a reference to a plain field
  of `w` alone.
- **Elements share their container's ties, unless their indices are known apart.** A kill
  through `xs[i]` is a kill through `xs[j]`, since `i` may equal `j`. Two indices, of
  an array or of a container of `std`, are known apart when both are literals that differ
  (`xs[0]`, `xs[1]`), or both are the same local that is not `mut`, plus or minus different
  literals (`xs[i]`, `xs[i + 1]`, `xs[i - 1]`). Such a
  local keeps its value until its binding runs again, as a `for` loop's does on the next pass,
  and from then on an element it indexed is any element. A call that kills the container's storage
  may have moved the elements, as `swap`, `reverse` and a sort do, so a view got before it is of any
  element after; `std`'s methods that only add at the end, `push`, `extend`, `reserve` and their like,
  leave the indices known. An index into a slice is of the slice: `s[0]` is any element of `xs` where
  `s` is `&mut xs[1..]` (T-1138). So appending one string of a list to
  its neighbour compiles, where the same element, or two indices not known apart, is refused:

  ```dz
  let mut names = List<String>()
  for i in 0..names.len() - 1 {
      let s = &mut names[i]
      s.push_str(names[i + 1].as_str())     // fine: `names[i + 1]` is another element
  }
  names[0].push_str(names[0].as_str())      // error[DZ0413]: the text read may move as it grows
  ```

  A clause still names elements as `[*]`: a function cannot say which element it kills. Nor are
  two indices of a type with an `Index` of the program's own known apart: `r[0]` and `r[1]` call a
  function, which may give one element for both (D-0272).
- **A call kills what its clause names, at the call's arguments.** At a call, a reference in a
  tie that the callee's clause kills is dead afterwards, and using it is an error:

  ```dz
  struct Enemy {
      pub x: i32 = 0
      pub hp: i32 = 10
  }
  struct World { pub enemies: List<Enemy> = List<Enemy>() }
  fn think(e: &mut Enemy, world: &mut World) kills world.enemies@items {
      world.enemies.push(Enemy{ x: e.x })
      e.hp -= 1
  }
  fn turn(world: &mut World, boss: &mut Enemy, i: usize) kills world.enemies@items {
      think(&mut world.enemies[i], world)    // error[DZ0413]: `e` points into `world.enemies@items`
      think(boss, world)                     // fine: `boss` is not in `world`
  }
  ```
- **A call may reach what it kills through one argument only.** A function is checked once,
  for every caller, with its parameters taken as separate places. So at a call, memory the
  clause kills may be reached through the argument the clause names it by, and no other
  (`DZ0420`): not by an argument pointing at what owns that memory, nor by one pointing into
  a value that the clause ends whole, `step(&w.bus, &mut w)` with `kills w`, nor by a second
  argument naming the same kill. Arguments may still share memory the call does not kill, and memory
  that cannot die, such as an `i32` field:

  ```dz
  struct World {
      pub names: List<String> = List<String>()
      pub score: i32 = 0
  }
  fn append_copy(dst: &mut List<String>, src: &List<String>) kills dst@items {}
  fn rebuild(world: &mut World, score: &i32) kills world.names@items {}
  fn total(a: &List<String>, b: &List<String>) -> usize { return a.len() + b.len() }
  let mut ys = List<String>()
  let zs = List<String>()
  let mut world = World{}
  append_copy(&mut ys, &ys)            // error[DZ0420]: `ys@items` dies through `dst`, and `src` reaches it
  append_copy(&mut ys, &zs)            // fine
  rebuild(&mut world, &world.score)    // fine: an `i32` owns nothing that can die
  let n = total(&ys, &ys)              // fine: `total` kills nothing
  ```

  A static the function names is one of its places too, kept apart the same way: what its
  clause kills in a static by name, no argument may reach (`DZ0420`). A signature does not say
  which statics a body reads, so a caller cannot keep its arguments apart from those, and the
  body does it instead: a kill through a `&mut` parameter ends the body's references into any
  static that may hold a value of the parameter's type, which a caller could have passed.

  ```dz error=DZ0413
  pub struct Scores {
      pub list: List<i32> = List<i32>()
  }

  static SCORES: Scores = Scores{}

  #[main_thread]
  fn grow_and_read(xs: &mut List<i32>) kills xs@items {
      let first = &SCORES.list[0]
      xs.push(1)               // `xs` may be `SCORES.list`
      println!("{}", first)    // error[DZ0413]: `first` may point into the array `push` moved
  }

  #[main_thread]
  on start() {
      SCORES.list.push(5)
      grow_and_read(&mut SCORES.list)
  }
  ```

  See D-0094.
- **A value with a `drop` uses its views when it is dropped**, at the end of its scope or when
  it is assigned over, since its `drop` may read them where no line shows it. A view struct
  with a `drop`, dropped after what it views was killed, is `DZ0413`. One with no `drop`, such
  as an iterator, is not.
- **What is got from a view struct with a `drop` ends with it** (D-0226). Its `drop` gives back
  the right to what it views, a texture unlocked or a buffer unmapped, so a use after it is
  `DZ0413` although the memory is still there. It does not matter how the value was got (a field
  read, a method's result `in self` or in any of its ties, a part or an element of either, a call
  that was lent the view struct, its base or a trait it implements), where it was kept since, or
  how the view struct ended: its scope, a move, `let _ = l`, a write over it, a call that says
  `kills l`.

  ```dz sketch
  view struct Lock {
      pub pixels: &mut []u8
  }

  impl Drop for Lock {
      fn drop(&mut self) { … }      // unlocks
  }

  let l = texture.lock()
  let p = l.pixels
  p[0] = 255                        // fine: `l` lasts
  let _ = l
  p[0] = 0                          // error[DZ0413]: used after `l`, which it was got from, ended
  ```

  - Moving one ends what it lent too, even to another local: get it again from there.
  - Its own methods may do as they like with it: `l.count()` ends nothing. One that gives back
    early, `unlock(&mut self)`, says `kills self`, and what was lent ends there.
  - What a list, a tuple or an optional of them lent ends with any of them, since which one an
    element is may change with no kill.
  - A body checked for any `view T`, or for a trait's value, takes it that it may be one. A
    function given a `T` by value that says its result outlives it, `fn last<view T: Iterate>(it:
    T) -> T::Item in it@*`, may be given none for that `T`: the call, or the function named as a
    value, is `DZ0413`. One that takes it by `&` may be.
  - One with no `drop` is only what it views: what is got from it outlives it, as `iter()`'s
    elements do their iterator.

### Views in structs and containers

**A view lives only where a reference does** (D-0093): in a local, a parameter, a result or a
temporary, never in a field or a plain type argument.

- A struct that must hold one, such as an iterator, is declared `view struct`, and is then a
  view itself, placed by the same rule. `std`'s iterators are view structs.
- A generic that may be given a view says so with `view` on the type parameter, and its body
  treats a value of it as one. A plain type parameter is never a view.
- A trait's associated type that an implementation may choose a view for is a `view type`, as
  `Iterate::Item` and `Iterable::Iter` are.

```dz sketch
view struct Numbered<view I: Iterate> {
    pub inner: I
    m_index: usize = 0
}
impl<view I: Iterate> Iterate for Numbered<I> { … }

fn count<view T: Iterate>(it: T) -> usize { … }
count(xs.iter())                    // fine: `T` may be a view
fn keep<T>(x: T) -> T { … }
keep(xs.iter())                     // error[DZ0517]: `SliceIter<i32>` is a view, and `T` is not `view`
let its = Box<SliceIter<i32>>(xs.iter())   // error[DZ0517]: `Box`'s `T` is not `view`
```

An implementation whose type is a `view struct` takes the struct's `view` parameters as `view`
too. Neither a union's payload nor a static holds a view. Each of these mistakes is `DZ0517`,
the same as a `&T` field of a struct that is not a view struct.

**A container may hold views, and is then a view itself.** A plain struct may take a `view`
parameter. It is a view exactly where that argument is one and a field holds the parameter,
through a pointer or another container, and otherwise it is what it always was. `std`'s
`List`, `Deque`, `HashMap`, `HashSet` and `SlotMap` do this, so words split from a line can be
kept in a list or counted in a map, in a local:

```dz
let line = "the cat saw the dog"
let mut words = List<&str>()          // a view: it lives where a reference does
for w in line.split(" ") {
    words.push(w)
}
let mut counts = HashMap<&str, i32>() // counted without a copy of a word
struct Parsed {
    words: List<&str>                 // error[DZ0517]: a field holds no view
    sizes: List<i32>                  // fine: `List<i32>` is no view
}
```

**An implementation for a plain parameter does not apply where the argument is a view.**
`Extend`, which copies a slice into a list without a `sends` to say so, is `impl<T: Clone>`,
so a list of words has no `extend`. An implementation that holds for a view is written
`impl<view T>`, and its body is checked as if `T` were a view. `Eq`, `Hash`, `Clone`, `Search`
and `Sort` are written so, so two lists of words compare, hash, key a map, sort and clone, and
the clone views the same text, not a copy of it. `Key<&str>`, whose `T` no field holds, is no
view. (D-0136)

**A container of views holds what it is given**, as an array of views does: whatever `push`,
`insert` or another `sends v to self` hands it. A kill of what any of it views ends the whole
container (`DZ0413` at a use after). What is read or taken back out points where it did, into
the text and not the container, so a word popped from a list outlives the list's `clear`:
`in self@home`, on a result that is a view only through a `view` parameter, says so (D-0097's
`@home`, read for a view). A function that hands a view to a container it was lent says so
with `sends w to xs` (`DZ0421` without), since the caller's container views it from then on. A
view of the function's own local handed there is `DZ0413`. A container of views frees only its
array when dropped and reads nothing it holds, so it may be made before the text it views. (D-0136)

**So does a view struct, or an array, a tuple or an optional of views**: what is stored in a part
of one, `h.text = s`, `row[0] = s`, or either through a `&mut`, is held by the whole from then on,
and a kill of it ends the whole. A new view replaces the old where no other part can hold one. A
view copied out, `let first = row[0]`, points where the part did, and outlives the array. **A
view of one leads to what it holds when that view is used**, not as it was taken: `let at = &h`
is dead while `h` holds a dead text (`DZ0413`), and alive again once `h` is given another. A
function that stores one in what it was lent says `sends s to h`, as for a container.

**A view read through a reference is what is kept there at that point**, not what was there when the
reference was made. The reference may be to a slice with no name, `&mut xs[..]`, or be kept in a view
struct, a tuple or a list itself. So a view that died is `DZ0413` to read whichever way it is read,
and writing one that lives in its place makes the reading valid again (T-1136):

```dz error=DZ0413
on start() {
    let mut a = [7, 7]
    let mut p = &mut a[..]
    {
        let mut b = List<i32>()
        b.push(5)
        p = &mut b[..]
    }
    println!("{}", p[0])      // what `p` refers to was in `b`
}
```

The name a `for` gives is such a reference too, whatever is walked: `for &mut x in m.values_mut() { x = b[..] }`,
over a map of slices, puts a view of `b` in `m`, so `m` may not be read once `b` has died (T-1143).

**Each pass of a loop takes its names from what the elements hold then.** Over references, slices, tuples of them or view structs, `for x in [&l[0], &l[1]]`,
a body that frees what an element refers to ends the loop's next pass, `DZ0413`, unless it leaves by `break`; so does one that frees what the closure of `m.filter(f)`
reads. A name over `[&mut a, &mut b]` refers to `a`, then to `b`, and not to the array: `x.push(1)` ends the views into both (T-1304).

**What a loop's item owns may grow**: `for &mut l in m.values_mut() { l.push(1) }`. The item is in what the loop walks, and so owns
neither that nor anything it is in, and the loop goes on, as does one around it: `for _, &mut g in m { for _, &mut l in g { l.push(1) } }`. It holds for a slice and
for an iterator that refers to one thing, which lends no `&mut` of its own. Any other view under `m` is ended. (T-1148)

A loop may walk down what it refers to, `if let &x = c.next { cur = x }` with `cur` a `(&Node)?`, or keep what is still to be seen in a `List<&Node>`. From the walk's
start in `a`, such a reference is somewhere in `a`, as one `in a@*` is: what frees any of `a` ends it, and what frees through a `&mut` one kills `a` (T-1305).

A method called through a reference kept in a struct, a tuple or an array acts on what that refers to: with `h.k` a `&mut t`, `h.k.at()`
gives a view of `t`, which ends when `t` is written and outlives `h` (T-1151). Writing over what such a field refers to, `w.items = List<Trail>()`,
is a kill of all that it owned, and `kills w.items` says so (T-1152).

A call takes its inputs as separate all the way down: one that leads to a view of what another lets
the call free, `f(&mut s, &mut b)` with `s` a slice of `b`, is `DZ0413`.

A view struct's constructor that has bound a reference field, `r = to`, writes to the caller's `to` when it
writes through `r`. It has no `sends`, so it may not store a view there (`DZ0421`): the program does that
after the struct is made, or by a method.

What a view struct views may go where a `&mut` in it leads, `out = view` in a method of `struct Slot { out:
&mut &str  view: &str }`. That is the caller's, so the method says `sends self.view to self.out` (`DZ0421`
without). A `drop` takes no `sends`, and a view struct taken by value has no field a clause can name, so
neither may do it.

**A view struct's tie on a view field names what the field views**, not the field. So a method
returning through it gives a result that outlives the view struct, in whatever the struct was
made from:

```dz
pub view struct SliceIter<T> {
    m_slice: &[]T
    m_index: usize = 0
    tie @items = m_slice
}
impl<T> Iterate for SliceIter<T> {
    fn get(&mut self) -> &T in self@items { return &m_slice[m_index] }
    …
}
fn first(xs: &List<i32>) -> &i32 in xs@items {
    let mut it = xs.iter()
    return it.get()                 // fine: in `xs`, not in the local `it`
}
```

A view struct names a tie for each thing it views, and lives while every one of them does
(D-0155). A result through one of them is in what that tie names. `std`'s iterators and
adapters declare theirs: `SliceIter`'s `@items`, `Split`'s `@text` and `@separator`, `Map`'s
`@inner` and `@f`, and those of the map iterators, which hold a reference.

**A raw pointer that a view struct ties is a view too** (T-1137). `raw: ^mut Device` with `tie @list =
raw` stands for what the constructor's `into @list` filled it from, so the struct is placed, returned
and ended as if `raw` were a `&mut Device`: a function that returns one says `in d`. A raw pointer that
no tie names says nothing of where it points, and is checked by nobody (§15.2, D-0240).

**A view struct may hold a reference**, `&T` or `&mut T`, and is placed as a reference is, so
the reference still lives only where references live. A reference has no zero value, so such a
struct has no defaults (§6.2):

- a literal names each reference field;
- a binding of the type needs a value: `let it: HashMapIter<K, V>` alone is an error;
- a reference field takes no `= default`;
- a constructor binds each reference field in its opening statements, before any other. There,
  `m_map = map` makes the field refer to `map`. Anywhere else, assigning to it writes through
  it, as for a local reference (§5.2), and through a `&T` that is an error;
- a reference field may not refer into the struct that holds it, which a copy or a move would
  leave behind.

Each of these mistakes is `DZ0574`. A tie on the field names what it refers to:

```dz
pub view struct HashMapKeys<K: Hash + Eq, V> {
    m_map: &HashMap<K, V>
    m_slot: usize = 0
    tie @items = m_map

    pub HashMapKeys(map: &HashMap<K, V> into @items) {
        m_map = map                     // binds: the first statements
        m_slot = first_entry_from(map, 0)
    }
}
impl<K: Hash + Eq, V> Iterate for HashMapKeys<K, V> {
    fn get(&mut self) -> &K in self@items { return m_map.key_at(m_slot) or unreachable }
    …
}
```

**A constructor says which tie each argument fills**, with `into @t` after the parameter's
type: `HashMapKeys(&map)` is in `map`, since `map` goes into `@items`. A bare `@t` is a tie of
the value being made. An argument with no `into` is only read, and the struct is not tied to
it, so a cursor lives on after the options it was made with change:

```dz
struct Options {
    pub start: usize = 0
}

view struct Cursor {
    m_text: &str
    m_pos: usize = 0
    tie @text = m_text

    pub Cursor(text: &str into @text, opts: &Options) {
        m_text = text                   // fine: `text` goes into `@text`
        m_pos = opts.start              // `opts` is only read
    }

    pub fn pos(&self) -> usize {
        return m_pos
    }
}

fn cursor_at(text: &str into @text, opts: &Options) -> Cursor {
    return Cursor(text, opts)
}

on start() {
    let src = String("abc")
    let mut opts = Options{}
    let c = cursor_at(src.as_str(), &opts)
    opts.start = 5                      // fine: `c` is in `src`, not in `opts`
    println!("{}", c.pos())
}
```

A function that builds a view struct over its parameters writes `into` the same way, as
`cursor_at` does, and its result is in those arguments, as an `in` over them would say. A
method that hands one out over its own parts says where with `in`:
`-> Edit in (self@ws, self@history)`.

**That does not say which tie is of which part** (D-0273), so each tie of the result may be of any of them, and two
may be of one. A call that lets one end what another may be of is refused, as two arguments of one place are:

```dz sketch
let mut m = both(&mut a, &mut b)     // fn both(…) -> Merge in (a, b)
m.push(1)                            // error[DZ0420]: ends `a@items`, and `m@from` may be of it
```

Where that matters, make the struct where it is used: its constructor says which argument fills each tie.

- `into @t` names a tie the struct declares (`DZ0915`).
- It goes on a reference, slice, `&str` or view parameter of a constructor, or of a function
  whose result is a view struct (`DZ0916`).
- A body that keeps in a field what no `into` lets it, keeps memory an `into` argument owns
  that its tie does not reach, or returns a struct over an argument with no `into`, is
  `DZ0414`. `dz fix` writes the `into @t`, and the `tie` over the field where the struct
  declares none.
- `into` is a keyword only there.

See D-0155.

**A view struct given to a function stands for what it views**, as a slice or a `&str` does.
A function's view inputs are its reference, pointer, slice and `&str` parameters and `self`,
and also a view taken by value: a view struct, or a value of a `view` parameter. A result `in`
a view struct whole is in what the struct views, so it outlives the struct, and an item
outlives the iterator it came from:

```dz
view struct Peek {
    pub at: usize = 0
    pub text: &str = ""
}
fn first<view T: Iterate>(it: &mut T) -> T::Item in it@* { return it.get() }
fn at_of(p: &Peek) -> &usize in p { return &p.at }      // error[DZ0414]: `at` is `p`'s own
fn at_named(p: &Peek) -> &usize in p.at { return &p.at } // fine: tied to `p` itself
let xs = List<i32>()
let mut it = xs.iter()
let a = first(&mut it)          // in `xs`, not `it`; dies when `xs` grows
```

Here `Peek` is a view struct with a plain field `at`. Such a result may not be a field holding no
view, since a caller ties it to what the struct views. Naming the field in `in` ties it to the
struct instead (`DZ0414` otherwise).

**What a view struct lends of its own is not lost where less is said of it** (T-1656). A trait cannot name a
field of a struct it does not know, so it says `in self@*`, and an implementation may say `in self.xs@items`,
a list of the struct's own. Where such a struct is given for a type parameter or as an object, what is got by
the trait is in the struct as well as in what it views:

```dz
struct Deck {
    pub cards: List<i32>
}
impl Index<usize> for Deck {
    type Output = i32
    fn index(&self, i: usize, _loc: SourceLocation) -> &i32 in self.cards@items { return &self.cards[i] }
}
fn top<view T: Index<usize>>(t: &T) -> &T::Output in t@* { return t.index(0) }

let mut deck = Deck{ cards: [7, 9] }
let card = top(&deck)
deck.cards.clear()
println!("{}", card)                    // error[DZ0413]: points into `deck`
```

A base and a function type know the struct, and name the field. An override whose result is in a field of the
struct's own, where the base says `in self@*`, is `DZ0909`, and a function given for a type that says `in o@*`
is `DZ0572`, in a tuple, an optional or a function's result too. Each is fine where the result is a reference to
a view struct, `-> &Card in o@*`, which a caller takes to be in the struct anyway.

A result of a `view` parameter's type, or of a projection of a `view type`
(`T::Item`), holds a view by the same rule, and is tied as one. Text and slices are views by
this rule too: `&str`, `&[]T`, and an optional of either (§5.3). `view` is a keyword only
before `struct`, `type` and a type parameter, so `let view = camera.view_matrix()` still means
what it says.

**A reference to a view may be handed on** (T-1140), where the function was given it by reference:

```dz
fn longer(a: &mut &[]i32, b: &mut &[]i32) -> &mut &[]i32 in (a, b) {
    if a.len > b.len { return a }
    return b
}
```

So may one to a view struct, `-> &mut Cursor in self`, to a list of views, or to a field that is a
view, `in self.text`. The result's type refers to a view, so a caller takes the result to be at the
view's own place and in what it views, both. It ends when the memory the view is of does or when
the view itself does, and a view written through it is one written to the caller's (`DZ0413`). A
view struct taken by value is the function's own copy, so a reference to it may not be returned
(`DZ0414`): take it by reference, or return the view.

**A `&` of a text, a slice or a reference is that view**, as it is when the `&` is taken: a `&&[]i32` is the slice, and not a
reference to the name that has it. So it is good for as long as the memory it is of, whatever becomes of that name: `look(&v)`, kept
when `v` has gone or has been given another slice, still shows the one that `v` was. A `&mut` of one refers to its place, and ends with it. (r512)

### What stays allowed, and what stays unchecked

**What stays allowed** is aliasing. `&mut xs[i]` beside `&xs[j]`, a write through a `&mut`
that moves nothing (`p.x += 1`), a borrow of one field while another changes: none of these
kills anything. A use is an error only when a call in between can move the memory the
reference points into. This is aliasing Rust refuses, and Dazzle keeps it on every thread:
only code that runs at the same time is held to a stricter rule, where a place one of them
writes no other touches (§22.3).

**What stays unchecked** is what `unsafe` vouches for (§1.1): a pointer made inside `unsafe`
by a cast or arithmetic, and a pointer stored in a struct (a context struct's `^mut World`,
§5.2), since the checker cannot know that it and a separate `&mut world` are one `World`.
Using either needs `unsafe`. A pointer a safe call returns is tied like a reference. `std`'s
own clauses are written by hand over `unsafe` code. They are trusted, and checked at run time
in debug builds (§14.2).

### The ties of `std`'s containers

| | `self@items` | `self[*]` |
|---|---|---|
| `push`, `insert_at`, `reserve` | kills | — |
| `pop`, `remove_at`, `swap_remove_at` | kills | kills |
| `clear`, `truncate`; assigning or dropping the container | kills | kills |
| `sort_by`, `swap`, `reverse` | kills | — |
| `len`, `get`, `first`, indexing | — | — |

**Taking an element out kills `self[*]`.** The element leaves with its own memory, which stays
valid while the value handed back lives. But a view into it was made through the container,
and nothing can follow the view to that value and end it when the value is dropped:

```dz
let mut names = List<String>()
names.push(String("ann"))
let s = names[0].as_str()
let x = names.swap_remove_at(0) // kills `names[*]`: `s` may point into `x`'s text
println!("{}", s)               // error[DZ0413]: `x` still lives here, but need not have
```

Since every element shares `[*]`, a view into another element's text ends too. Moving elements
within the container (`swap`, `sort_by`) hands none out, so it leaves `[*]` alone.

`String`'s `push_str` and `push` kill `self@text`. `HashMap`, `HashSet` and `SlotMap` follow
`List`. A map's `insert` and `replace` kill `self[*]` as well, since a value they replace is
handed back or dropped.

### Homes and `sends`

**Every value that owns memory has a home**: the region or heap the compiler placed it in
(§14.6), named by the tie `@home`, which no struct declares (`tie @home` is `DZ0581`). A
value's home is the shortest of its parts' homes, and a part's home is never shorter than its
owner's: a list assigned to a field of a struct in a region may be on the heap, but not the
other way round. Each part keeps its own home, per path, as every tie is kept:
`store.saved@home` may be the heap while `store@home` is a region, so moving `store.saved` out
is judged by the heap, and moving `store` whole by the region. (D-0097)

**A `sends` clause** says what a function hands from one input to another. It is written after
the return type with its `kills`, in either order:

```dz sketch
fn give(from: &mut List<String>, store: &mut Store)
    kills from@items, from[*], store.names@items
    sends from[*] to store

pub fn push(&mut self, v: T) kills self@items sends v to self
pub fn append(&mut self, other: &mut List<T>) kills self@items, other@items, other[*] sends other[*] to self
fn stash(xs: &mut List<String>) kills xs@items, xs[*], KEPT sends xs[*] to KEPT
```

- **What is sent** is a parameter taken by value, a `&T` or a `&[]T` going to something that holds
  views among them (`sends n to into` of an `into: &mut List<&i32>`), or what a `&mut` parameter, `&mut self` or a
  static holds (`from[*]`, `from`, the same home). A view of what a static owns, kept in what the function was lent, is sent too:
  `fn pick(t: &mut &str) sends NAMES to t { t = NAMES[0].as_str() }`, after which `t` ends when `NAMES` is cleared. A closure
  has no clause to say it in, so it may not keep one, and a constructor may not (`DZ0414`). (T-1366) **Where it goes** is a `&mut` parameter,
  `&mut self` or a static (`DZ0583` otherwise). `to` is a word only here, and a pair without
  it is `DZ0220`.
- **What stays inside one value is said too** (T-1406, T-1408). A view struct's method that moves what one tie views to another says
  `sends self@b to self@a`, and one that keeps, in a view of its own, a list of its own says `sends self.list to self.v` (`DZ0421`
  without). A caller keeps what a tie names by its owner, and a constructor promised which argument fills which: a swap
  that says nothing would leave both wrong.
- **What is sent from an input is killed in it**: `from[*]` above, and `other[*]` in `append`.
  A caller's view into an element's own memory, an inner list's array, was tied to `from`, and
  after the call it is `store`'s to free, which no later kill of `from` would say.
- **A caller places by it.** Lending a list to `give` beside `store` makes its elements go
  where `store` lives, so the caller places the list in a home that outlives `store`'s. Lent
  to a function that sends nothing out of it, the list keeps its region, and so does
  everything stored into it. A function given a container builds what it hands the container
  in the container's own home (§14.6).
- **It is checked both ways**, as `kills` is. A body that hands an input's memory to another
  input without saying so is `DZ0421`, and a pair the body never does is `DZ0422`; `dz fix`
  writes the clause. Inside one function nothing is refused: the compiler places each local so
  that it outlives where its memory goes.
- **Generic code writes it for every `T`**: `fn move_last<T>(xs: &mut List<T>, out: &mut
  List<T>) … sends xs[*] to out`, which says nothing for a `T` that owns no memory.

**An owned result says whose home it is in** with `in`, as a view says where it points.
`pop(&mut self) -> T? in self@home` hands back an element that is still in the list's home,
and a function that returns a parameter taken by value returns it in that parameter's home:

```dz
fn last_of(xs: &mut List<String>) -> String in xs@home kills xs@items, xs[*]
fn largest<T: Ord>(a: T, b: T) -> T in (a@home, b@home)
```

A caller keeps such a result where the argument is, not where it keeps results it is given
fresh. The body is held to it both ways (`DZ0421`, `DZ0422`), and `dz fix` writes it where no
`in` is written yet. `@home` names nothing anywhere else: not in a `kills` clause, not on a
view's or a parameter's `in`, not in a `sends` path, and not on a value that owns no memory
(`DZ0582`). (D-0097) The one exception is `self@home` itself on a `virtual` or `override`
method, or a method of an abstract type, whatever the base owns: the value behind a base
reference may be a derived type's, which may own memory, and through the base the result is
wherever that value was placed, as for a trait's `self` (D-0170).

**Where there is no body, `sends` and `in x@home` are promises**, as `kills` is. A trait
method's say the most an implementation may send and whose homes its result may be in, and a
function type's say the most a function stored in it may. A call through the trait, through a
bound or through a value of the type places by those alone. So:

- an implementation's own may say no more than its trait's (`DZ0573`);
- an override's no more than the method it overrides (`DZ0909`). So `sends` on a `virtual` method is a
  promise for its overrides, though it has a body, which is not held to sending it (D-0271): the
  base's `virtual fn keep(&mut self, s: String) sends s to self {}` lets an override keep `s`;
- a function fits a function type only when the type's cover its own (`DZ0584` for `sends`,
  `DZ0572` for `in`).

A pair is covered by one whose two paths are the same or above it, parameter by position. A
home is covered by the same input's or an owner's, since a part's home is never shorter. With
none written, a trait method or a function type promises to send nothing and to build its
result for its caller. A function type writes them after its result, in either order with
`kills`, more than one pair parenthesised:

```dz
trait Source {
    fn make(&mut self) -> String? in self@home kills self
    fn keep(&mut self, s: String) kills self sends s to self
}

fn take(f: fn(xs: &mut List<String>) -> String in xs@home kills xs, xs: &mut List<String>) -> String in xs@home kills xs
fn put(f: fn(xs: &mut List<String>, s: String) kills xs@items sends s to xs, xs: &mut List<String>) kills xs@items
```

See D-0097.

**What goes where no clause can name is on the heap.** A function may put what it is given in a
static behind a `Mutex`, a channel, a thread or an `Rc`, any of which may outlive every region.
Nothing is written for it. The compiler reads it from the bodies, those a trait, a base or a
function value may run included, and a caller of such a function builds what it hands over on
the heap, whatever the clauses say of the other places it may go.

`std` says this for every container: `sends` on `List`'s `push`, `insert_at` and `append`, on
`HashMap`'s `insert`, `replace` and `get_or_insert`, and on `HashSet`'s and `SlotMap`'s
`insert`; `in self@home` on `List`'s `pop`, `remove_at` and `swap_remove_at`, `HashMap`'s `replace`
and `remove`, and `SlotMap`'s `remove`. `Box(…)` needs none: a constructor's value holds what
it is given.

### What the check reports

| Code | Mistake |
|---|---|
| `DZ0413` | a use after a kill |
| `DZ0414` | a return outside its `in` |
| `DZ0415` | a clause that leaves a kill out, reported with the clause the body needs, which `dz fix` writes |
| `DZ0570`, `DZ0571` | a returned view that does not say where it points |
| `DZ0568`, `DZ0572`, `DZ0584` | a function stored where its function type's clauses promise less than its own: for `kills`, for `in`, for `sends` |

A debug build also checks `std`'s trusted clauses at run time (§14.2).

**Safe code the check cannot follow is refused** (`DZ0436`), rather than accepted unchecked.
That is a view whose provenance the check lost, or a call whose kill it cannot place. Outside
`unsafe`, a shape the check does not model could hide a use of freed memory. What it cannot
follow inside `unsafe { … }`, or at a call into C or C++, is left to what vouches for it, as
§1.1 says.
