# 6. Value semantics: ownership, copy, move, drop

This is the heart of the language. Everything else is ordinary.

## 6.1 The three special members

A struct has at most one of each — a constructor, a `drop` and a `clone`:

```dz
struct Buffer<T> {
    pub Buffer(capacity: u32) { ... }   // constructor: name matches the struct, no return type
}

impl<T> Drop for Buffer<T> {        // destructor
    fn drop(&mut self) { ... }
}

impl<T: Clone> Clone for Buffer<T> {  // copy constructor, for the instances it covers
    fn clone(&mut self, other: &Self) { ... }
}
```

The constructor is a member, since it is how a value comes to exist. `drop` and `clone` are
implementations of the standard library's `Drop` and `Clone` traits (§7.6): they are
behaviour a type has, and a bound can then ask for it — `T: Clone`. They are stricter than
other implementations, because they become the struct's C++ destructor and copy constructor
and so are part of its definition: written in the struct's own module, for the struct itself
— every instance, `impl<T> Drop for Buffer<T>`, never one — and `impl Drop`'s parameters take
no bounds, since a destructor cannot exist for some instances and not others. Neither is
ever called by name: `drop` runs at the end of a scope, and `clone` on every `a.clone()`
(§6.3). `[DECIDED — §18.31, D-0106]`

That is the complete list. There is no move constructor, no move assignment, no copy
assignment, no default constructor to write, no rule of five. The compiler synthesises
whatever C++ needs from these three (§6.6).

## 6.2 Default initialisation

**Every value is always initialised.** There is no uninitialised memory in Dazzle.

```dz
let f: File          // fully constructed, fields at their declared defaults
let n: i32           // 0
let p: ^Player       // null
let v: Vec3          // all fields at defaults: x, y and z are 0
```

A field's default is its `= expr` initialiser if it has one, otherwise the zero value of
its type. Defaults are evaluated in declaration order. A reference has no zero value, so a
view struct holding one has no defaults: it is built by a literal or a constructor, which
binds the reference first (§6.7).

`let f: File` is legal only if `File` can be default-initialised **where it is written**, as
in C++ (`DZ0590`) `[DECIDED — D-0115]`:

- a type with constructors needs one callable with no arguments and visible there (§4), so a
  private constructor keeps `let x: T` out, and so does having only constructors that take
  arguments;
- a type without constructors needs a default for each field: its declared one, or its type's,
  judged from the type that declares the field;
- an array or a tuple needs one for each element;
- `Box`, `Rc` and `Weak` default to `null` (§14.5).

**A value built at its default, of a type with constructors, is built by that one**: `let x:
T`, and a field left without `= …`, run the constructor callable with no arguments, its
parameters at their defaults, as `T()` would, and so are placed where that call would be
(§14.6): `items: List<u8>` is `items: List<u8> = List<u8>()`. A type without constructors
is built from its fields' defaults, as `T{}` would be. `[DECIDED — D-0115, r206]`

A generic body is checked once, so its `let x: T` is asked of each instance. A constructor
assigns, at its top level and before any `return`, every field with no declared default whose
type has no default there, a field of a type parameter included.

This is what makes the comment in your `Buffer::clone` true *and checkable*: `clone` always
runs on a defaults-initialised object, so an early `return` out of it leaves a valid empty
value rather than a half-built one.

## 6.3 Plain data, and `clone`

A type is **plain data** if it has no `drop`, no `own` field and no `impl Clone` of its own,
and every field is plain: the numbers, `bool`, `char`, an enum, a pointer `^T`, a reference,
a `&str`, a slice, and a struct, tuple, array, optional or union of them, such as a `Vec3`.
**Plain data copies** wherever it is used by value: a copy and a move of it are the same
bytes, so a program cannot tell them apart. A type parameter is never plain, whatever it is
given: a generic body means one thing for every instance (§6.4).

**Everything else moves** when it is used by value (§6.4), and is copied only when the copy is
written: `a.clone()`. A type is **cloneable** — it is `Clone` — when

- it is plain data, **or**
- it has an `impl Clone` that applies to it — `impl<T: Clone> Clone for Buffer<T>` covers
  `Buffer<f32>` and not `Buffer<File>` — **or**
- it has no `drop` and no `own` field, and every field is cloneable: a struct of `String`s
  clones field by field.

Every cloneable type satisfies a `T: Clone` bound, whether or not it has an `impl Clone`, and
`a.clone()` is a method of each, so it chains: `names[i].clone()`. Calling it on a value that
is not cloneable is an error (`DZ0403`). One that is not is **move-only**: it can be moved and
never copied.

```dz
struct File {
    handle: own ^u64
}

impl Drop for File {
    fn drop(&mut self) { close(handle) }
}

let f  = File("save.dat")
let f2 = f              // moves: `f` is gone
let f3 = f2.clone()     // error: File cannot be cloned
                        //   help: it declares a `drop`, so copying it would release the
                        //         same resource twice: move the value instead, or give
                        //         `File` an `impl Clone`
```

**A binding never copies a value that is not plain.** `for s in names` over a
`List<String>`, `if let s = self.name` and `case Circle(c)` would each be a copy, and are an
error (`DZ0403`): refer to the value with `&s`, and write `s.clone()` where a copy is wanted.
A loop over an array the function owns is the exception: it moves the elements out (§6.4).
`[DECIDED — D-0106]`

`own` on a field is what flips the switch. It is not a comment — it is the declaration that
this struct is responsible for a resource, and it makes the whole struct move-only.

**`own` describes the struct, not the pointer.** An `own ^T` *value* is one pointer, and
reading one — comparing it to `null`, dereferencing it, handing it to a release function —
copies a pointer and nothing else. What is move-only is the struct that declares the field,
because that is the thing with a `drop` to run. Anything else would make `if handle != null`
inside `File::drop` a move out of `self`. `[DECIDED]`

Acquiring ownership is an ordinary assignment: a plain `^T` may be stored into an `own ^T`
field, which is what keeping the pointer a C library's create function or `malloc` returned (§14, §15) has to mean. The reverse is also allowed
— an `own ^T` satisfies a `^T` — so `own` narrows nothing at the use site. `[DECIDED]`

## 6.4 Move semantics

**A value that is not plain data moves when it is used by value**: bound by `let`, assigned,
passed to a parameter, returned, put in a literal or a container. Nothing is written for it;
the compiler always knows, and there is one way a value moves. Afterwards the source is
**moved-from**, and the compiler tracks that with flow analysis:

```dz
let a = String("hello")
let b = a
println!("{}", a.length())   // error: `a` was moved on line 2 and cannot be used
                             //   fix: `let b = a.clone()`
```

A use after a move is `DZ0401`, and its fix writes `.clone()` where the value moved. The
analysis is flow-sensitive and handles branches:

```dz
let s = String("x")
if cond {
    consume(s)
}
use(s)                      // error: `s` is moved on some paths reaching here
```

What is not used by value is not moved: a method's receiver, the operand of `&`, the base of
a `.` or an index, a comparison's operands, a formatting macro's arguments. A loop over an
array the function owns, binding each element by value, moves the elements out when they are
not plain: `for r in rs` consumes `rs`, and a later use of it is `DZ0401`. A loop over an
iterator moves the iterator into the loop. `[DECIDED — D-0106]`

At runtime a moved-from value is **reset** — not left in some unspecified state. This is a
deliberate divergence from C++. A field whose default is a constant goes back to it. A field
whose default runs code — `= Counted()`, `= String("text")`, or a type with a zero-argument
constructor — is left **empty** instead: numbers zero, pointers null, an optional `none`, and
a struct's fields by this same rule. A union whose default runs code keeps its variant, with
its payload emptied. **A move runs none of the program's code**, so running the moved-from
value's `drop` is always safe and always a no-op for the resource. It costs a few stores; it
removes an entire category of bug. `[DECIDED — D-0116]`

**A local a function returns is moved too**, like any other value used by value. `return l`
hands `l`'s value to the caller, and `l`, reset, is dropped as the function ends, so a `drop`
that prints shows it at its defaults. It happens on every C++ compiler and in every shape of
function: unlike C++, Dazzle never leaves it to the compiler whether a returned local is
dropped. Plain data has no `drop`, so there is nothing to see. `[DECIDED — D-0143]`

**A generic body moves a `T` always**, since `T` may not be plain: `let b = a` in a
`Buffer<T>` moves `a` for `Buffer<i32>` as for `Buffer<File>`, and the body writes
`a.clone()` under `T: Clone` to keep it. One rule for every instance is what keeps a generic
body honest. `[DECIDED — §18.33, D-0106]`

**A move needs a place the function owns.** A move resets its source, and a `&`, a `^`, a
`static` or an array element is not something the function has the right to reset — so
reading a `String` by value through `p^`, through a reference's field, or out of `xs[i]` is an
error (`DZ0402`), whose fix writes `.clone()`. A local, a by-value parameter, and a field of
either are fine, and a field moved out of a local is tracked per field. `[DECIDED]`

**`take` and `replace` move out of a place behind `&mut`.** `std`'s `take(&mut x)` hands back
the value `x` holds and leaves `x` at its defaults, as a moved-from local is left, and
`replace(&mut x, v)` hands it back and puts `v` in its place: a level put away is
`kept.push(take(&mut level))`, not a copy of it. Each says `kills x` in its signature, so a
reference into the old value ends with the call (§6.7). `take` needs `x`'s type to have
defaults where it is called (§6.2, `DZ0590` at the call); `replace` does not. They are Rust's
`mem::take` and `mem::replace`. What `take` leaves is built in `x`'s own home (§14.6, D-0097):
a list in a region is emptied there, and grows there again, as an event queue taken and
refilled every frame does. `[DECIDED — D-0141]`

**`move(x)` is not written any more** (`DZ0423`, whose fix removes it). It was how a value was
moved before values moved by default; `move` stays a reserved word, so old code gets that
error rather than an unknown name. `[DECIDED — D-0106]`

**A move hands on ownership, not memory.** The value's memory stays in its **home**, the
region or heap the compiler placed it in (§14.6), so `let b = a` is a pointer steal however
much `a` owns. Ownership may therefore move only to an owner whose home dies no
later than the value's. Inside one function the compiler sees every move and places the
value at its birth in a home that outlives everywhere it goes; across a call, the
signature says where ownership goes, with `sends` and `in x@home` (§6.7). A move never
copies by itself, and nothing is decided at run time. `[DECIDED — D-0097]`

The same flow analysis handles **use-before-assignment** for the cases where default
initialisation does not apply (a `let` with no type and no initialiser is rejected outright;
a partially-moved struct field is tracked per field), and **definite return**: a function
that promises a value must produce one on every path. An exhaustive `switch` counts as
returning if every arm does, since §10.3 already proved there is no other path.

**What is *not* checked:** whether a `^T` made in `unsafe` dangles. Whether a `&T` is
used after a call moved or freed what it points at *is* checked, by ties (§6.7); Dazzle had
no lifetime system until D-0091, and ties are a light one: since a reference is never stored
in a field (D-0003), they never appear on a struct that holds references. `[DECIDED; revised
by D-0091]`

## 6.5 Drop

A type's `drop` runs deterministically:

- at the end of the enclosing scope, in **reverse declaration order**;
- before a value is overwritten by assignment;
- when the owner of the value is itself dropped (fields drop in reverse declaration order);
- on a moved-from value — but harmlessly, since the value has been reset (§6.4). A local a
  function returned is one (D-0143).

`defer { ... }` runs a block at scope exit. **A scope's drops and its `defer`s run together,
in reverse order of declaration**: a `defer` runs after the drops of the locals declared
after it and before those of the locals declared before it, so every local it can name is
still alive. It is for the non-RAII cases (`defer profiler::end_zone()`).

```dz
let l = Loud{ name: String("first") }
defer { println!("defer sees {}", l.name) }
let m = Loud{ name: String("second") }
// at the scope's end: drop second, defer sees first, drop first
```

**A temporary is dropped at the end of its statement** — a value a call or a literal makes
that nothing binds, such as the `String` in `String(name).as_cstr()`. (`&make()`
written out is the exception: it lives to the end of the block, §14.2.) So a view into a
temporary — a `&str`, `&cstr`, slice, reference or pointer taken from it through a method,
a field, an index or a slice — may be handed to a call in the same statement, which
finishes first, but **keeping one is an error** (`DZ0407`): by `let`, by assignment, or by
`return`. Bind the owner first, `let owned = String(name)`, and take the view from
it. A function's result is not followed into its arguments, since what it returns need
not point into them. `[DECIDED — D-0081]`

**A type with an `own` field and no `drop` is an error.** `[DECIDED — §18.4]`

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

## 6.6 How this lowers to C++

Everything above becomes ordinary C++ special members, which is why Dazzle does not have to
implement destruction ordering, temporary lifetime, or exception safety itself — C++ already
does, correctly, and every C++ debugger and profiler already understands it.

| Dazzle | Generated C++ |
|---|---|
| `Buffer(cap)` | `Buffer(uint32_t cap)` |
| `impl Clone`'s `clone` | `Buffer(const Buffer& other)` — body runs on a defaults-initialised `*this`; `a.clone()` calls it |
| `impl Drop`'s `drop` | `~Buffer()` |
| any other `impl`'s method | a free function taking the receiver first: `Mul_f32__Vec2__mul(const Vec2& self, float rhs)` |
| a move (any by-value use of a value that is not plain) | `Buffer(Buffer&& o)` — memberwise steal, then reset `o` (§6.4) |
| `b = a.clone()` | `~Buffer(); new (this) Buffer{}; clone(other);` + self-assignment guard |
| move assignment | `~Buffer(); new (this) Buffer{}; steal(o); reset(o);` |
| move-only type | copy constructor and copy assignment `= delete`d |

The copy-assignment lowering is exactly the `drop() + reset-to-defaults + clone()` sequence
your `Buffer` comment describes, so the invariant it relies on is guaranteed by codegen.

Deleting the C++ copy constructor for move-only types means that even if Dazzle's own flow
analysis had a hole, the C++ compiler catches the copy as a second line of defence.

## 6.7 Ties and `kills` clauses

A reference must never be used after the memory it points into has moved or been freed.
Ownership (§6.4) already rules out a use after a move; **ties** rule out the other half: a
reference into storage that a call has since grown, shrunk or replaced. `[DECIDED — D-0091]`

```dz
let n = counts.get_or_insert(word, 0)
counts.insert(other, 1)       // may grow the table
n += 1                        // error: `insert` kills `counts@items`, and `n` points into it
```

**A tie** is a span during which some memory is valid, written `@name`. A struct declares
its ties among its members, `tie @name = path, …`, saying what memory of its own each one
stands for. The paths start at the struct's fields, private ones included: a tie is a public
name for that private memory, so a signature can mention it without exposing a field (§4).
A path ending at a pointer field names the memory the pointer owns; one ending anywhere else
names everything there. A tie naming plain data, numbers or an array of them, names those
bytes themselves, inside the value: a short `String`'s text.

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

A tie belongs to the type, not to whoever uses it: it is not a generic parameter, and every
`List` has its own. A struct declares each tie once, `DZ0567` otherwise, and a base's ties are
its derived types' too.

**A tie may stand for several places**, listed together. A `HashMap` keeps its hashes, keys
and values in three arrays that grow as one, so `tie @items = m_hashes, m_keys, m_values`;
a `SlotMap`, three lists that change together, has `tie @items = m_values@items,
m_slot_of@items, m_slots@items`. A path naming the tie names all of them, and they live and
die together: a kill through any one ends a view into another, and a clause naming the tie
says no more than a body that kills only one of them. A path goes on past such a tie only where
every place under it has the same type.

**`tie [*]` says where the elements are**: the memory `[*]` names (below) for a type with
an `Index` or an `Iterable` implementation. Inside `List`, the elements are `m_data[i]`,
behind a pointer; `tie [*] = m_data[*]` is what makes `&m_data[i]` a view in `self@items`
whose element is `self[*]`, so growing the array ends the view and leaves what the element
owns alone. `[*]` on a pointer field names the array it points at, and on a pointer
parameter whose target has no elements, the value it points at: a function destroying it
says `fn free(state: ^mut State) kills state[*]`. A type that declares
no `tie [*]` still has `[*]` in its signatures; only its own body cannot follow its
elements.

**A tie path** names memory: a parameter, `self` or a static, then fields visible wherever the
function is, declared ties, and `[*]` for any element. In a `kills`, a path that ends without
a tie means every tie under it; in a result's `in`, the place's own bytes (below).

| Path | What it names |
|---|---|
| `list@items` | the array: what `&list[i]` points into |
| `list[*]@text` | the text of any element of a `List<String>`: what `list[i].as_str()` points into |
| `list[*]` | everything every element owns |
| `list` | everything the list owns |

`list@items` and `list[*]@text` are separate places, but **a view inside an element dies with
the array**: what a path reaches from an element through no pointer's storage is in the
element's own bytes, which move when the array does. A `String` keeps text of up to 15 bytes
in place (§14.2), so `list[i].as_str()` dies when the list grows, sorts or swaps, as
`&list[i].name` does, and so does a method's reference into an element, `list[i].left_of()`.
What an element owns behind a pointer stays where it is: a view into one inner list of a
`List<List<i32>>` survives pushing another.

`[*]` names the elements of what a `for` can walk: an array, a slice, or a type with an
`Index<usize>` or an `Iterable` implementation. Through `Index` the elements have a type, so a
path can go on into them (`list[*]@text`). A type that can only be iterated, a `SlotMap` or a
`HashMap`, is named whole at `[*]`, keys and all; a path that goes on past it goes into the
part of an entry that can change, the type of the last place its `tie [*]` lists, which for
a map is its values: `world.actors[*].mind`, `by_id[*].effects@items`. So a call that changes
one part of an entity leaves a caller's view into another alive, whichever container holds
the entities. A `HashSet`'s entries are keys, which nothing changes in place, and a path
stops at them, as it does at a tie standing for a pointer field, which names that memory as
a whole. `[DECIDED — D-0137]`

**Every reference carries a tie**, known where it is made, except a `const &str`, which
points into static storage that nothing kills (§5.3): `&mut world.enemies[i]` is in
`world.enemies@items`. A reference parameter may say where it points, which is then checked
inside the function: `e: &mut Enemy in world`.

**So does every reference a function returns.** The signature says where it points with
`in`: `pub fn first(&self) -> (&T)? in self@items`. A result that may be in any of several
places names them in parentheses, and a kill of any one ends it:

```dz
fn longer(a: &str, b: &str) -> &str in (a, b) { … }
```

**A place an `in` names is that place's own bytes**: the value, with its fields held inline,
but not what it owns behind a pointer, which a path goes on to name (`in w.hero.pack@items`).
A `kills` path is the place and everything under it, since killing a place destroys what it
owns; a view is ended by a kill of its place, or of anything holding it, and not by one
strictly inside it. So a change made through a result does not end it:

```dz
fn hero_of(w: &mut World) -> &mut Actor in w.hero { return &mut w.hero }

let h = hero_of(&mut w)
h.pack.push(5)          // kills `w.hero.pack@items`: the array, not the `Actor` `h` is
h.hp = 3                // fine
let first = &h.pack[0]
h.pack.push(1)
println!("{}", first)   // DZ0413: it was in the array that moved
```

The body is held to it: returning anything the place owns behind a pointer, or anything in
a part of it whose bytes change when that part is killed (a union's payload, a short
`String`'s text, `@text`), is `DZ0414`, and the result says the deeper place instead,
`in w.hero.pack@items` or `in w.hero.name@text`. A result of another type than the place it
is in, `-> &mut Actor in w`, is somewhere in the place's own bytes, but its caller cannot
tell where, so takes it as anywhere under the place, as `@*` says. Naming the place itself,
`in w.hero`, makes it exact. A path ending in a tie is the memory that tie names, whatever
the type: `-> &str in s@text` is in the text, `-> &mut T in self@[T]` in `T`'s part. And a
place reached through a view, a parameter `s: &str` or a field `m_text: &str` that a `tie`
names, is what the view points at, as a parameter `w: &mut World` is the `World`.
`[DECIDED — D-0155]`

**`@*` is anywhere under a place, what it owns included**: `-> &T in self@*`. It is for a
result that may be anywhere, a trait method or a function type, which have no body to say
more, or a `pub` function keeping room to change, as a wide `kills` does. A change made through such a result
is one anywhere under the place, so it ends every other view into it. `@*` ends a result's
`in` and is written nowhere else (`DZ0914`): a `kills` already names everything a place
owns.

**Every result that points says `in`**, naming places under the function's **view inputs**:
a reference, a pointer, a slice or a `&str` parameter, or `self`. Leaving it out is
`DZ0439`, and `dz fix` writes the narrowest clause the body's returns give: `in w.hero` for
`return &mut w.hero`, `in w.hero.pack@items` for `return &w.hero.pack[0]`, `in (w.hero,
w.villain)` for a body returning from both, and the parameter itself from four places under
it. A method with no body has no returns to read, and a `virtual` one or a trait's default
is shared by everything that overrides it, so those get `in self@*`. `[DECIDED — D-0155]`
With more than one view input and no `in`, the error is `DZ0570`, which names them; with
none, a reference, slice or `&str` result points into nothing the caller can see die
(`DZ0571`), and text that never dies is a `const &str` instead. A function type says it too
(below). An `extern fn`, which is C's and whose signature the importer writes, may leave `in`
out: its result is then anywhere in its one view input. `[DECIDED — T-0465]`

```dz
fn strip_prefix(&self, prefix: &str) -> (&str)? in self   // `prefix` is an input too
fn title() -> const &str                                   // `-> str` is DZ0571
```

The same holds for a result that **holds** a view: a struct (an iterator such as `iter()`'s
`SliceIter`), a tuple or an optional with one inside, other than behind a pointer field. So
`let it = xs.iter()`, then `xs.push(1)`, then using `it` is a use after a kill, and so is
a half of `s.split_once("=")` after `s` changes. Three results hold no view the check
follows: one that holds a view only through a type parameter (`pop(&mut self) -> T?` hands
back the element, whose views point wherever they did, not into the list, though its memory
is the list's, `in self@home`, below), a raw pointer or `^cstr` with no input, which may own
what it points at, and an `extern fn`'s with no input, which is C's memory.

**A `kills` clause** says which ties a function may end, after the return type:

```dz
pub fn push(&mut self, v: T) kills self@items
pub fn clear(&mut self) kills self@items, self[*]
pub fn len(&self) -> usize                              // no clause: kills nothing
pub fn spawn(world: &mut World, e: Enemy) kills world.spawned@items
fn rebuild(world: &mut World) kills world               // anything reachable from `world`
```

- **No clause means the function kills nothing, and a clause is the most the body may
  kill.** The compiler works out what each body kills — through what it assigns, moves and
  drops, and the clauses of what it calls — and holds the clause to it: a kill the clause
  leaves out is an error where it happens. The clause may say more than the body does, a
  path the body never kills or one wider than what dies, and a caller is held to what it
  says. `[DECIDED — D-0135]`

  ```dz
  fn fill(xs: &mut List<i32>) {
      xs.push(1)             // error: `push` kills `xs@items`, and `fill` has no `kills xs@items`
  }
  fn look(xs: &mut List<i32>) kills xs@items {
      println!("{}", xs.len())   // fine: a caller's references into `xs` end at the call
  }
  fn reset(w: &mut World) kills w {
      w.enemies.clear()      // fine: `w` covers `w.enemies@items, w.enemies[*]`
  }
  ```

  So a `pub` function may promise room to grow, `kills world`, and a change inside it that
  stays within the promise changes no signature, its own or a caller's. A kill left out comes
  with the clause the body needs, what is written kept and the kill added, which `dz fix`
  writes and the editor offers as a fix, and the editor shows the clause a body needs while
  it is being written, and what a body kills beside a clause that says more. Every function
  says it, private ones included, so a signature always tells what a call can invalidate,
  and a change to a body never breaks a caller somewhere else without the signature changing
  too.

  **What `dz fix` writes.** The paths that say exactly what dies, while there are fewer than
  four under one parameter; from four, the parameter itself, `kills self`, whether or not
  they are everything it owns. A long clause says "most of the world" at length, and every
  field its type gains changes it and each caller's that lists the same paths. A function
  used as a value keeps its exact clause, since the function type it is stored in may allow
  no more, and a clause that already lists four paths is added to as it stands.

  **A caller that needs less killed** is told where its reference dies: when the call's
  clause says more than its body kills, and what the body kills leaves the reference alone,
  the error names the narrower clause to write on that function, and on those it calls that
  say more than they kill too, and the editor offers the edit. `dz fix` makes it only to
  clauses it wrote itself in the same run; one its author wrote is a promise, and is left.
  `[DECIDED — D-0142]`
- **A view's memory is the caller's, however the view is held.** What a clause names through a
  view struct's field is ended in what the field views: `kills w.items[*].points@items`
  ends the caller's list, which its other views point into. Through a view taken by value no
  clause can name anything (DZ0564), so a body may end nothing through one, not by a copy of
  it or from an optional either (DZ0415): take it as `&mut`, `w: &mut Write`, and say what
  dies. Moving or dropping the view itself, and its own fields, are the function's own. `[DECIDED — D-0126]`
- **A constructor says it too**, after its parameters and any base initialiser, where a
  function's return type would be: `Registry(all: &mut List<i32>) kills all@items { … }`.
  What it builds is not yet anyone's, so it names only what its parameters reach.
- **Where there is no body to hold it to**, the clause is a promise only: a trait method
  without a default, an `extern fn`, a function type. An implementation's own clause is
  held to its body, as anywhere, and may name no more than the trait's; so may its
  result's `in`, which with none written is in its one view input (`DZ0573` otherwise). A
  call through the trait reads only the trait's, so `kills self@items` under a trait's
  `kills self`, or `in self@items` under a trait's elided `self`, is fine, and the reverse is
  not.
- **An override is held to the method it overrides** the same way (§7.3). A call through a
  `&Base` is compiled against the base's declaration, clauses and all, whichever body it
  reaches, so an `override` may kill no more than the base's `kills` says, and its result may
  point into no more than the base's `in` (`DZ0909` otherwise), whether or not the base's
  method has a body: a `virtual fn` that kills nothing may still say `kills self` for its
  overrides (D-0135). It may promise less, and a call on the derived type itself reads its
  own clause:

  ```dz
  pub struct Shelf {
      pub books: List<i32>
      pub notes: List<i32>

      pub virtual fn file(&mut self) kills self.books@items {}
  }

  pub struct Bookcase : Shelf {
      pub override fn file(&mut self) kills self.notes@items {   // error: DZ0909
          notes.push(1)
      }
  }
  ```

  `Shelf::file` promises that `notes` survives, so a caller holding `&s.notes[0]` across
  `s.file()` is accepted, and a `Bookcase` there would free what it reads. (r203, T-0238)
- **A clause names only what is visible wherever the function is.** A private method may
  name a private field (`kills self.m_things@items`); a `pub` one names a tie the struct
  declares for it (`tie @things = m_things@items`, then `kills self@things`).
- **A path may start at a static** (§7.7), named as an expression names it: `SCORES`, or
  `world::SCORES` from another module. A static is one place for the whole program, so its
  kills are no caller's own: every caller names them in its clause too, up to an entry
  point (`main`, a `#[test]` or a `#[bench]`), which needs no clause for them because
  nothing called it. A function's clause names only a static every caller can see, so a
  `pub` function's names a `pub` static (`DZ0563`). A result tied to one says so with `in`,
  `fn first() -> &i32 in SCORES.list@items`. A kill of a static inside `unsafe` is vouched
  for there and is no kill a clause must name. `[DECIDED — D-0094]`
- **A trait method's clause is the most an implementation may kill**, and a function type's
  is the most a function stored in it may; a function type names its parameters when its
  clause does:
  `fn(world: &mut World) kills world`. There, more than one path is parenthesised,
  `kills (w.a@items, w.b@items)`, since a comma after a bare path would begin the next
  parameter of whatever the type is written in.
- **A function fits a function type whose clause covers its own**: every path the
  function's clause names is one the type names, or under one, parameter by position. A
  function type with no clause promises to kill nothing, so only a function that kills
  nothing fits it (`DZ0568` otherwise), and a call through a value of the type kills what
  the type's clause names, at the call's arguments:

  ```dz
  fn spend(l: &mut Ledger) kills l.lines { l.lines.push(1) }
  fn run(f: fn(l: &mut Ledger), l: &mut Ledger) { f(l) }
  run(spend, l)                           // error: `spend` kills `l.lines`; the type, nothing
  fn run(f: fn(l: &mut Ledger) kills l.lines, l: &mut Ledger) kills l.lines { f(l) }
  ```

  The clause is not part of the type's identity: two function types that differ only in it
  are one C++ type. A pointer to a C function has no clause, and fits only a type with no
  `&mut` or `^mut` parameter, which can kill nothing.
- **What holds a function type does not drop its clauses.** A value fits a wider clause only
  where it is copied or read. Inside a generic argument, behind a `&mut`, `^mut` or `[]mut`,
  and in a trait method's or an override's parameters and result, the clauses must say the
  same on both sides, `#[main_thread]` (§22.5) and `lends` (§22.12) included: a
  `List<fn(l: &mut Ledger) kills l.lines>` is not a `List<fn(l: &mut Ledger)>`, whose
  reader would call `spend` as killing nothing. Two branches, or two elements of an array
  literal, take the type of the one the other fits. (r169, T-0300)
- **A function type says where its result points**, as a declaration does: with `in` after
  the result, `fn(a: &Enemy, b: &Enemy) -> &Enemy in (a, b)`, naming its parameters to do
  so. With one view input and no `in` the error is `DZ0439`, and `dz fix` writes `in a@*`,
  anywhere in it, since the type has no body to say less; several view inputs and no `in` is
  `DZ0570`, and a view from none is `DZ0571`, as for a declaration. This holds wherever a
  function type is written: a parameter, a result, a field, a binding's type. `[DECIDED —
  T-0465]` A call through a value of the type gives a result tied as
  the type says, and a function fits only a type whose `in` covers its own, parameter by
  position (`DZ0572` otherwise): `first(a, b) -> &T in a` fits `-> &T in (a, b)`, and not the
  other way round. An `in` after a function type's result belongs to the type, never to a
  parameter holding it.
- **A call with no clause to read** — a C or C++ function, a pointer from C — kills
  everything reachable through its `&mut` and `^mut` arguments.

**What kills what.**

- **Moving or dropping a place kills every tie under it**, inline storage included.
- **Writing a place kills what the old value owned, and its payload.** Assigning over a value
  ends every view into memory it owned — a `String`'s text, a `List`'s array — and, for a
  tagged union or an optional, every reference into its payload, since the variant may change.
  A plain value is overwritten where it is, so a reference into it stays valid, as it does
  after `p.x += 1`:

  ```dz
  let x = &body.at.x
  body.at = Vec2{ x: 1, y: 2 }        // fine: `x` still points at `body.at.x`; kills nothing
  let s = body.name.as_str()
  body.name = String("new")     // kills `body.name`: the old text is freed
  ```

  A clause reaches as far as a write does: a function given `&mut w` can free what `w` owns
  or change its payloads, but cannot move `w`, so `kills w` leaves a reference to a plain
  field of `w` alone.
- **Elements share their container's ties, unless their indices are known apart.** A kill
  through `xs[i]` is a kill through `xs[j]`, since `i` may equal `j`. Two indices are known
  apart when both are literals that differ (`xs[0]`, `xs[1]`), or both are the same local
  that is not `mut` plus or minus different literals (`xs[i]`, `xs[i + 1]`, `xs[i - 1]`).
  Such a local keeps its value until its binding runs again, as a `for` loop's does on the
  next pass, and from then on an element it indexed is any element. So appending one string
  of a list to its neighbour compiles, where the same element, or two indices not known
  apart, is refused:

  ```dz
  for i in 0..names.len() - 1 {
      let s = &mut names[i]
      s.push_str(names[i + 1].as_str())     // fine: `names[i + 1]` is another element
  }
  names[0].push_str(names[0].as_str())      // error: the text read may move as it grows
  ```

  A clause still names elements as `[*]`: a function cannot say which element it kills.
  `[DECIDED — T-0168]`
- **A call kills what its clause names, at the call's arguments.** At a call, a reference
  in a tie that the callee's clause kills is dead afterwards, and using it is an error:

  ```dz
  fn think(e: &mut Enemy, world: &mut World) kills world.enemies@items {
      world.enemies.push(Enemy::spawn(e.x))
      e.hp -= 1
  }
  think(&mut world.enemies[i], &mut world)   // error: `e` points into `world.enemies@items`
  think(&mut boss, &mut world)               // fine: `boss` is not in `world`
  ```
- **A call may reach what it kills through one argument only.** A function is checked once,
  for every caller, with its parameters taken as separate places, so at a call, memory the
  clause kills may be reached through the argument the clause names it by, and no other
  (`DZ0420`): not by one pointing at what owns that memory, nor by a second argument naming
  the same kill. Arguments may still share memory the call does not kill, and memory that
  cannot die, such as an `i32` field:

  ```dz
  fn append_copy(dst: &mut List<String>, src: &List<String>) kills dst@items { … }
  append_copy(&mut ys, &ys)            // error: `ys@items` dies through `dst`, and `src` reaches it
  append_copy(&mut ys, &zs)            // fine
  fn rebuild(world: &mut World, score: &i32) kills world.names@items { … }
  rebuild(&mut world, &world.score)    // fine: an `i32` owns nothing that can die
  total(&xs, &xs)                      // fine: `total` kills nothing
  ```

  A static the function names is one of its places too, kept apart the same way. What its
  clause kills in a static by name, no argument may reach (`DZ0420`). And since a signature
  does not say which statics a body reads, a caller cannot keep its arguments apart from
  those, so the body does: a kill through a `&mut` parameter ends its references into any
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
      println!("{}", first)    // error: `first` may point into the array `push` moved
  }

  #[main_thread]
  fn main() {
      SCORES.list.push(5)
      grow_and_read(&mut SCORES.list)
  }
  ```

  `[DECIDED — D-0094, T-0469]`
- **A value with a `drop` uses its views when it is dropped**, at the end of its scope or
  when it is assigned over, since its `drop` may read them where no line shows it. A view
  struct with a `drop`, dropped after what it views was killed, is `DZ0413`; one with no
  `drop`, such as an iterator, is not.

**A view lives only where a reference does** (D-0093): in a local, a parameter, a result
or a temporary, never in a field or a plain type argument. A struct that must hold one,
such as an iterator, is declared `view struct`, and is then a view itself, placed by the
same rule; std's iterators are view structs. A generic that may be given a view says so
with `view` on the type parameter, and its body treats a value of it as one; a trait's
associated type that an implementation may choose a view for is a `view type`, as
`Iterate::Item` and `Iterable::Iter` are. A plain type parameter is never a view.

```dz sketch
view struct Numbered<view I: Iterate> {
    pub inner: I
    m_index: usize = 0
}
impl<view I: Iterate> Iterate for Numbered<I> { … }

fn count<view T: Iterate>(it: T) -> usize { … }
count(xs.iter())                    // fine: `T` may be a view
fn keep<T>(x: T) -> T { … }
keep(xs.iter())                     // error: `SliceIter<i32>` is a view, and `T` is not `view`
let its = Box<SliceIter<i32>>(xs.iter())   // error: `Box`'s `T` is not `view`
```

An implementation whose type is a `view struct` takes the struct's `view` parameters as
`view` too. Neither a union's payload nor a static holds a view. All of these are `DZ0517`,
the same as a `&T` field of a struct that is not a view struct.

**A container may hold views, and is then a view itself.** A plain struct may take a
`view` parameter: it is a view exactly where that argument is one and a field holds the
parameter, through a pointer or another container, and otherwise what it always was. std's
`List`, `Deque`, `HashMap`, `HashSet` and `SlotMap` do, so words split from a line are kept
in a list or counted in a map, in a local:

```dz
let mut words = List<&str>()          // a view: it lives where a reference does
for w in line.split(" ") {
    words.push(w)
}
switch words[0] { … }
let mut counts = HashMap<&str, i32>() // counted without a copy of a word
struct Parsed {
    words: List<&str>                 // error: a field holds no view (DZ0517)
    sizes: List<i32>                  // fine: `List<i32>` is no view
}
```

An implementation for a plain parameter does not apply where the argument is a view:
`Extend`, which copies a slice into a list without a `sends` to say so, is `impl<T: Clone>`,
so a list of words has no `extend`. One that holds for a view is written `impl<view T>`, and
its body is checked as if `T` were a view: `Eq`, `Hash`, `Clone`, `Search` and `Sort` are,
so two lists of words compare, hash, key a map and clone, and the clone views the same text,
not the original. `Key<&str>`, whose `T` no field holds, is no view. `[DECIDED — D-0136]`

**A container of views holds what it is given**, as an array of views does: whatever
`push`, `insert` or another `sends v to self` hands it, and a kill of what any of it views
ends the whole container (`DZ0413` at a use after). What is read or taken back out points
where it did, into the text and not the container, so a word popped from a list outlives
the list's `clear`: `in self@home` on a result that is a view only through a `view`
parameter says so (D-0097's `@home`, read for a view). A function that hands a view to a
container it was lent says it with `sends w to xs` (`DZ0421` without), since the caller's
container views it from then on; a view of the function's own local handed there is
`DZ0413`. A container of views frees only its array when dropped and reads nothing it holds,
so it may be made before the text it views. `[DECIDED — D-0136]`

**A view struct's tie on a view field names what the field views**, not the field: a method
returning through it gives a result that outlives the view struct, in whatever the struct
was made from.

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
(D-0155, revising D-0093 point 3); such a result is in what its tie names. std's iterators
and adapters declare theirs: `SliceIter`'s `@items`, `Split`'s `@text` and `@separator`,
`Map`'s `@inner` and `@f`, and the map iterators', which hold a reference.

**A view struct may hold a reference**, `&T` or `&mut T`, and is placed as one is, so the
reference still lives only where references live. A reference has no zero value, so such a
struct has no defaults (§6.2): a literal names each reference field, a binding of the type
needs a value (`let it: HashMapIter<K, V>` alone is an error), and a reference field takes
no `= default`. A constructor binds each reference field in its opening statements, before
any other: there, `m_map = map` makes the field refer to `map`; anywhere else, assigning to
it writes through it, as for a local reference (§5.2), and through a `&T` that is an error.
A reference field may not refer into the struct that holds it, which a copy or a move would
leave behind. Each of these is `DZ0574`. A tie on the field names what it refers to:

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
type: `HashMapKeys(&map)` is in `map`, since `map` goes into `@items`. A bare `@t` is a tie
of the value being made. An argument with no `into` is only read, and the struct is not
tied to it, so a cursor lives on after the options it was made with change:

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

fn main() {
    let src = String("abc")
    let mut opts = Options{}
    let c = cursor_at(src.as_str(), &opts)
    opts.start = 5                      // fine: `c` is in `src`, not in `opts`
    println!("{}", c.pos())
}
```

A function that builds a view struct over its parameters writes the same, as `cursor_at`
does, and its result is in those arguments, as an `in` over them would say; a method that
hands one out over its own parts says where with `in`, `-> Edit in (self@ws,
self@history)`. `into @t` names a tie the struct declares (`DZ0915`), on a reference,
slice, `&str` or view parameter of a constructor or of a function whose result is a view
struct (`DZ0916`). A body that keeps in a field what no `into` lets, keeps memory an `into`
argument owns that its tie does not reach, or returns a struct over an argument with no
`into`, is `DZ0414`; `dz fix` writes the `into @t`, and the `tie` over the field where the
struct declares none. `into` is a keyword only there. `[DECIDED — D-0155]`

**A view struct given to a function stands for what it views**, as a slice or a `&str` does.
A view input is a reference, a pointer, a slice or a `&str` parameter, or `self`, and also a
view taken by value: a view struct, or a value of a `view` parameter. A result `in` a view
struct whole is in what the struct views, so it outlives the struct, and an
item outlives the iterator it came from:

```dz
fn first<view T: Iterate>(it: &mut T) -> T::Item in it@* { return it.get() }
let mut it = xs.iter()
let a = first(&mut it)          // in `xs`, not `it`; dies when `xs` grows
fn at_of(p: &Peek) -> &usize in p { return &p.at }      // error: `at` is `p`'s own
fn at_named(p: &Peek) -> &usize in p.at { return &p.at } // fine: tied to `p` itself
```

What such a result may not be is the struct's own storage — a field holding no view, or the
struct itself behind a reference — since a caller ties it to what the struct views; naming
the field in `in` ties it to the struct instead (`DZ0414` otherwise). A result of a `view`
parameter's type, or of a projection of a `view type` (`T::Item`), holds a view by the same
rule, and is tied as one. `view` is a keyword only before `struct`, `type` and a type
parameter, so `let view = camera.view_matrix()` still means what it did. Text is a view
by this rule, `&str` and `(&str)?` (§5.3); slices become views with T-0110, and until then are
values.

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
own clauses are written by hand over `unsafe` code, and are trusted, and checked at run time
in debug builds (§14.2).

The ties of `std`'s containers:

| | `self@items` | `self[*]` |
|---|---|---|
| `push`, `insert`, `reserve` | kills | — |
| `pop`, `remove`, `swap_remove` | kills | kills |
| `clear`, `truncate`; assigning or dropping the container | kills | kills |
| `sort_by`, `swap`, `reverse` | kills | — |
| `len`, `get`, `first`, indexing | — | — |

**Taking an element out kills `self[*]`.** The element leaves with its own memory, which
stays valid while the value handed back lives; but a view into it was made through the
container, and nothing can follow it to that value and end it when the value is dropped:

```dz
let s = names[0].as_str()
let x = names.swap_remove(0)    // kills `names[*]`: `s` may point into `x`'s text
use(s)                          // error, though `x` still lives; it may not by then
```

Since every element shares `[*]`, a view into another element's text ends too. Moving
elements within the container (`swap`, `sort_by`) hands none out, so it leaves `[*]`
alone.

`String`'s `push_str` and `push` kill `self@text`. `HashMap`, `HashSet` and `SlotMap` follow
`List`; a map's `insert` and `replace` kill `self[*]` as well, since a value they replace is
handed back or dropped.

**Every value that owns memory has a home**: the region or heap the compiler placed it in
(§14.6), named by the tie `@home`, which no struct declares (`tie @home` is `DZ0581`). A
value's home is the shortest of its parts' homes, and a part's is never shorter than its
owner's: a list assigned to a field of a struct in a region may be the heap's, but not the
other way round. Each part keeps its own, per path, as every tie is: `store.saved@home` may
be the heap while `store@home` is a region, so moving `store.saved` out is judged by the
heap, and moving `store` whole by the region. `[DECIDED — D-0097]`

**A `sends` clause** says what a function hands from one input to another, after the return
type with its `kills`, in either order:

```dz sketch
fn give(from: &mut List<String>, store: &mut Store)
    kills from@items, from[*], store.names@items
    sends from[*] to store

pub fn push(&mut self, v: T) kills self@items sends v to self
pub fn append(&mut self, other: &mut List<T>) kills self@items, other@items, other[*] sends other[*] to self
fn stash(xs: &mut List<String>) kills xs@items, xs[*], KEPT sends xs[*] to KEPT
```

- What is sent is a parameter taken by value, or what a `&mut` parameter, `&mut self` or a
  static holds (`from[*]`, `from`, the same home); where it goes is a `&mut` parameter,
  `&mut self` or a static (`DZ0583` otherwise). `to` is a word only here. A pair without one
  is `DZ0220`.
- **What is sent from an input is killed in it**, `from[*]` above and `other[*]` in
  `append`: a caller's view into an element's own memory, an inner list's array, was tied to
  `from`, and after the call it is `store`'s to free, which no later kill of `from` would say.
- **A caller places by it.** Lending a list to `give` beside `store` makes its elements
  go where `store` lives, so the caller places the list in a home that outlives `store`'s;
  lent to a function that sends nothing out of it, the list keeps its region, and so does
  everything stored into it. A function given a container builds what it hands the
  container in the container's own home (§14.6).
- **It is checked both ways**, as `kills` is: a body that hands an input's memory to
  another input without saying so is `DZ0421`, and a pair the body never does is `DZ0422`;
  `dz fix` writes the clause. Inside one function nothing is refused: the compiler places
  each local so that it outlives where its memory goes.
- **Generic code writes it for every `T`**: `fn move_last<T>(xs: &mut List<T>, out: &mut
  List<T>) … sends xs[*] to out`, which says nothing for a `T` that owns no memory.

**An owned result says whose home it is in** with `in`, as a view says where it points:
`pop(&mut self) -> T? in self@home` hands back an element that is still in the list's
home, and a function that returns a parameter taken by value returns it in that
parameter's home:

```dz
fn last_of(xs: &mut List<String>) -> String in xs@home kills xs@items, xs[*]
fn largest<T: Ord>(a: T, b: T) -> T in (a@home, b@home)
```

A caller keeps such a result where the argument is, not where it keeps results it is given
fresh. The body is held to it both ways (`DZ0421`, `DZ0422`), and `dz fix` writes it where
no `in` is written yet. `@home` names nothing anywhere else: not in a `kills` clause, not on
a view's or a parameter's `in`, not in a `sends` path, and not on a value that owns no
memory (`DZ0582`). `[DECIDED — D-0097]`

**Where there is no body, `sends` and `in x@home` are promises**, as `kills` is: a trait
method's say the most an implementation may send and whose homes its result may be in, and
a function type's the most a function stored in it may. A call through the trait, through a
bound or through a value of the type places by those alone, so an implementation's own may
say no more than its trait's (`DZ0573`), an override's no more than the method it overrides
(`DZ0909`), and a function fits a function type only when the type's cover its own
(`DZ0584` for `sends`, `DZ0572` for `in`). A pair is covered by one
whose two paths are the same or above it, parameter by position; a home by the same input's
or an owner's, since a part's home is never shorter. With none, a trait method or a function
type promises to send nothing and to build its result for its caller. A function type writes
them after its result, in either order with `kills`, more than one pair parenthesised:

```dz
trait Source {
    fn make(&mut self) -> String? in self@home kills self
    fn keep(&mut self, s: String) kills self sends s to self
}

fn take(f: fn(xs: &mut List<String>) -> String in xs@home kills xs, xs: &mut List<String>) -> String in xs@home kills xs
fn put(f: fn(xs: &mut List<String>, s: String) kills xs@items sends s to xs, xs: &mut List<String>) kills xs@items
```

`[DECIDED — D-0097, T-0202]`

`std` says this for every container: `sends` on `List`'s `push`, `insert` and `append`,
on `HashMap`'s `insert`, `replace` and `get_or_insert`, and on `HashSet`'s and `SlotMap`'s
`insert`; `in self@home` on `List`'s `pop`, `remove` and `swap_remove`, `HashMap`'s
`replace` and `remove`, and `SlotMap`'s `remove`. `Box(…)` needs none: a constructor's
value holds what it is given.

The checker reports a use after a kill (`DZ0413`), a return outside its `in`
(`DZ0414`), and a clause that leaves a kill out (`DZ0415`), with the clause the body needs,
which `dz fix` writes (`DZ0416` and `DZ0417`, a clause naming more than dies, were retired
by D-0135); a returned view that does not say where it points (`DZ0570`,
`DZ0571`); and a function stored where its function type's clauses promise less than its
own (`DZ0568` for `kills`, `DZ0572` for `in`, `DZ0584` for `sends`). A debug build also
checks `std`'s trusted clauses at run time (T-0116, r102).

**Safe code the check cannot follow is refused** (`DZ0436`, T-0275), rather than accepted
unchecked. That is a view whose provenance it lost, or a call whose kill it cannot place.
Outside `unsafe`, a shape the check does not model could hide a use of freed memory. What it
cannot follow inside `unsafe { … }`, or at a call into C or C++, is left to what vouches for
it, as §1.1 says.
