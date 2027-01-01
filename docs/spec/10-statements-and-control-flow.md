# 10. Statements and control flow

This section covers `if`, the loops (`while`, `loop`, `for`), `switch`, `defer`, casts and
blocks as values.
Each avoids a trap of C's: a condition is always a `bool`, braces are always written, a
`switch` never falls through, a loop over a container says on its binding whether it copies
an element or refers to it, and a cast never has undefined behaviour.

## 10.1 `if`

`if` runs its first block when its condition is `true`, and its `else` block, if any,
otherwise:

```dz
if x > 0 {
    ...
} else if x < 0 {
    ...
} else {
    ...
}
```

- **No parentheses around the condition, and the braces are always written.**
- **The condition must be a `bool`.** There is no truthiness and no conversion of a pointer
  to `bool`: write `if p != null`.
- **`if let x = v { … }`** takes the value out of a `T?`, a `^T` or a handle (`Rc`, `Weak`,
  `Box`), for the first block only (§9.4, §14.5).

**An `if` with an `else` is a value** where one is wanted: `let s = if k { a } else { b }`.
Each block's last expression is its arm's value.

**Where a type is wanted of the whole, it is wanted of each arm**, which converts to it as a `let` of that type
converts its value: `let c: &Shape = if k { &square } else { &circle }`, and so in a `return`, an argument, a field, an
assignment and an arm of another. An arm that does not is `DZ0501` there. (D-0251)

**Where none is, the arms must agree on one type**:

- An arm that is an untyped literal takes the type of the others, and must fit it as a
  literal written with that type must: `if k { x } else { 300 }` with `x: u8` is `DZ0502`.
- Arms that disagree where the value is used are `DZ0501`, reported at the arm that differs.
  Where the value is not used, the `if` is a statement and its arms may be anything.
- An arm that reads an element through `Index` gives the element's value, as `let x = xs[i]`
  does (§11.2).

A `switch`'s arms are joined the same way (§10.3). (D-0140)

## 10.2 `while`

`while` runs its body as long as its condition is `true`, testing it before each pass:

```dz
while running {
    ...
}
```

There is no `do`/`while`.

**`break` and `continue` may name a label**, to leave or continue an outer loop:

```dz
outer: loop {
    for &e in entities {
        if e.id == target { break outer }
    }
}
```

**Neither carries a value.** A loop is a statement, so there is nothing for a value to
become. A result is assigned to a variable declared before the loop. (D-0028)

**`loop`** runs its body until a `break` leaves it or a `return` leaves the function. It
takes a label as `while` and `for` do:

```dz
fn next_token(&mut self) -> Token {
    loop {
        let c = self.peek()
        if c != ' ' {
            return self.token_at(c)
        }
        self.advance()
    }
}
```

**A `loop` that no `break` leaves never ends but by `return`.** That means no `break` is
written in it, and none naming its label from a loop inside it. Nothing after such a loop
runs, so a function that promises a value may end with it, as `next_token` does.

**A `while` may always end, whatever its condition.** So a function ending in `while true`
still needs a `return` after it (`DZ0405`). (D-0102)

**`while true` is a warning**, `DZ0906`, with `loop` as its fix. `dz fix` applies it and
keeps a label: `outer: while true {` becomes `outer: loop {`. (D-0102)

## 10.3 `switch`

`switch` picks the one arm that matches a value: a variant of an enum or union, a member of a C
union whose recipe names its tag (§15.2), or a constant.

```dz
switch state {
    case Idle          { ... }
    case Walking(w)    { speed = w.speed }
    case Falling(&mut f) { f.time += dt }      // writes into the union
    default            { ... }
}
```

- **It is exhaustive over unions and enums.** A missing variant is an error that lists which
  are missing (`DZ0513`). `default` covers the rest, and a `switch` has one (`DZ0548`). The
  editor offers a "fill in missing cases" action.
- **There is no fallthrough, ever.** So `break` and `continue` inside an arm act on the
  enclosing loop: there is nothing in a `switch` to break out of.
- **`case A, B { ... }` matches several variants**, when none of them binds a payload. `_` binds
  nothing, so `case A(_), B(_)` is one, whatever each holds. A name in such an arm is `DZ0547`:
  which payload it would be depends on the variant. So is a binding of an enum's variant, which
  holds nothing.
- **A payload binding holds the payload exactly as a `for` binding holds an element**
  (§10.4). `case Walking(w)` is a copy that cannot be changed, `case Walking(&w)` a read-only
  reference, and `case Falling(&mut f)` a writable one. `&mut` needs the value switched on to
  be writable: a `let mut`, a `&mut` or a `^mut`. A payload that cannot be copied is bound
  with `&` or `&mut`. (D-0043)
- **`switch` is also an expression**, when its arms agree on a type or each converts to the one wanted, as
  an `if`'s do (§10.1).
- **Naming the same variant or value in two labels is an error** (`DZ0548`): the later one
  could never match. Labels are compared by the value they have in the subject's type, so for a
  `u8` `case 200u8 + 100u8` is `case 44`.

**An integer, a `char`, a `bool` or a `&str` is matched against constants** instead of
variants. A label is anything known while compiling, of the subject's type: a literal, a
`const`, a constant of a type (`Limit::LOW`), an enum's number (`Key::Up as i32`), or arithmetic
on those. A name that nothing has is `DZ0301`. With no matching arm
and no `default`, nothing runs. So where the `switch`'s value is used it needs a `default`
(`DZ0513`), unless it is on a `bool` and has both.

```dz
switch key {
    case 'w', 'k'          { move_up() }
    case KEY_ESCAPE        { quit() }
    case FIRST_SLOT + 1    { select(1) }
    default                { }
}

switch command {
    case "quit" { return }
    case "help" { print_help() }
}
```

**A float cannot be switched on** (`DZ0501`), since a float is never matched exactly.

**A bare name in a label is a variant** when the subject is an enum or union, and a constant
otherwise, so `case Idle` and `case MAX` are written the same way.

## 10.4 `for`

`for` runs its body once for each element of a sequence: a range, an array, a slice, a
container, or an iterator.

```dz
for i in 0..count           { ... }     // exclusive
for i in 0..=count          { ... }     // inclusive
for c in text               { ... }     // iterates chars of a str
for e in entities           { ... }     // e is a copy of each element
for &e in entities          { ... }     // e refers to each element
for &mut e in entities      { ... }     // e refers to each element, and may change it
for i, &e in entities.indexed() { ... } // a pass count, then the element
for id, &btn, &mut state in query { ... } // a tuple element, taken apart
```

**What it goes over is evaluated once**, before the first pass, and the loop goes over that,
whatever the body does with where it was kept: `for x in xs { xs = other }` runs over the slice
`xs` was when the loop began, and `for x in p.cells { p = q }` over the first array. The body may
not free the first one's memory, even once `xs` is another (`DZ0413`, §6.7). The elements are
read as each pass reaches them, so what the body writes in an array it is looping over, `cells = other`
of a local included, later passes see.

### Ranges

**A range's bounds are evaluated once**, before the first pass: the start, then the end
(§7.2). `for i in 0..xs.len()` runs as many passes as `xs` had elements when the loop began,
whatever the body pushes, and `for i in 0..next()` calls `next()` once. A bound that should be
read again on every pass belongs in a `while` loop's condition. (D-0099)

**A range with no end** counts up until the body leaves, by `break` or `return`: `for i in
5.. { … }`. It counts to its type's largest value, and the step past that panics (§9.8):
there is no next number, and wrapping to the smallest would start the count again.

It is written only where its end is known: the head of a `for`, and a cut, `xs[5..]`, which
ends at the sequence's length (§11.2). Anywhere else it is refused (`DZ0913`): held in a
`let`, passed to a function, counted through `indexed()`, or in a `parallel for`, it would be
a value with no end to hold. A range ends with its line: `let r = 3..` does not take the next
line for its end.

### How a binding holds its element

**How a binding holds its element is written on the binding**, not on the sequence, as C++
writes `auto`, `const auto&` and `auto&`. (D-0042)

- **`e`** is a copy that cannot be changed, of an element that is plain data (§6.3). Writing
  `e.hp -= 1` would change a copy and nothing else, so it is an error, with a help pointing
  at `&mut e`. An element that is not plain data, a `String` or a type with a `drop`, is
  never copied by a binding (`DZ0403`): refer to it with `&e`, and write `e.clone()` where a
  copy is wanted. Over an array the function owns, such a loop consumes the array instead
  (below). (D-0106)
- **`&e`** refers to the element, read-only. Nothing is copied.
- **`&mut e`** refers to the element and may change it: `e.hp -= 1`, or `e = 0` for a number,
  writes into the sequence (§5.2). The sequence must be writable, a `let mut` array, a `&mut`
  or `^mut` to one, or a `&mut []T`, and an iterator must hand out `&mut` references
  (`DZ0507` otherwise).

**`&e` and `&mut e` need an element that lives somewhere.** An array, a slice, and an
iterator whose `get` returns `&T` or `&mut T` provide one. A range's numbers, an iterator
whose `get` returns a value, and a consuming loop do not, and take only `e` (`DZ0549`). So an
iterator's `Item` decides what its loops may ask for: a query that returns `&mut State` can
be written through, and one that returns `&State` cannot.

**A tuple element is taken apart by naming its parts**, without parentheses: `for id, &btn,
&mut state in query` over an `Item` of `(EntityId, &Button, &mut State)`. Each part takes its
own `&` or `&mut`. A part that is itself a reference refers to what it names; the other parts
live where the tuple does. The number of names must be the tuple's size (`DZ0549`), so
several names always mean the parts of one element and never anything else.

**Consuming.** `for e in entities`, over an array the function owns whose elements are not
plain data, moves each element out into `e` and leaves `entities` moved-from (§6.4). An array
the function owns is a local, a by-value parameter, or a field of either. A value used by
value moves, and the loop uses the array that way. It is the one way to take such elements by
value. A loop over an iterator moves the iterator into the loop, which drops it as it ends, by `break`
and `return` too. (D-0106)

### Counting, mapping and filtering

**A pass count** comes from `indexed()`: `for i, e in xs.indexed()` binds a `usize` counting
passes from zero, then the element, with the same choice of `e`, `&e` or `&mut e`. In a
loop's head it works on anything `for` does: an array, a slice, a range, a container, an
iterator.

**Anywhere else, `indexed()` is a value**, of the standard library's **`Indexed<I>`**: an
iterator whose `Item` is `(usize, I::Item)`.

- A container has it as a method of `Iterable`, `xs.indexed()`, which numbers a fresh
  `xs.iter()`.
- An iterator that can be copied has it too, and numbers from where it is.
- One that cannot, a `List`'s `iter_mut()`, is numbered by handing it to `Indexed`,
  `Indexed(it)`, which takes it by value, since a method takes its receiver only by reference
  (§7.3).

So `let pairs = xs.indexed()` can be kept, passed to a function that takes a `T: Iterate`,
and looped over later. A loop's head that names `indexed()` makes the same passes and binds
the same values as a loop over that `Indexed`. In addition it may write through `&mut e`,
number an array or a range, and number an iterator in place.

**Mapping and filtering are values the same way.** `xs.map(f)`, of `std`'s **`Map<I, U>`**,
hands out `f`'s result for each element. `xs.filter(keep)`, of **`Filter<I>`**, hands out the
elements `keep` returns `true` for. Each is a method of `Iterable`, over a fresh `xs.iter()`.

- `f` and `keep` are `view fn`s, so what is usually passed is a closure that reads the locals
  around it: `for e in enemies.filter(fn(e) { return e.hp > floor }) { … }`. `U` is what the
  closure returns (§7.8).
- **They chain**: what each gives has all three again, `for id in enemies.filter(alive).map(fn(e)
  { return e.id }) { … }`, and so have the iterators of `std`'s containers, `scores.values().filter(f)`,
  and a slice, `a[..].filter(f)` (T-1618).
  The next step goes on, on a copy, from where the one before it is. One over an iterator that
  cannot be copied is handed to `Map(it, f)` or `Filter(it, keep)` by value.
- Each is a view of the container and the closure (§6.7).
- An element `keep` keeps is asked of the iterator again when it is handed out, so a
  `Filter` over a `Map` calls `f` twice for it.

### How `for` runs

`for e in xs` is the three `Iterate` methods (§8.5), with the iterator in a scope of its own
so the loop variable may shadow anything outside it:

```dz sketch
{
    let mut it = <xs as an iterator>
    while it.valid() {
        let e = it.get()
        { ... body ... }
        it.advance()
    }
}
```

**`<xs as an iterator>`** is `xs` itself when it implements `Iterate`. Otherwise it is
`xs.iter()` from **`Iterable`**, or `xs.iter_mut()` from **`IterableMut`** when a binding is
`&mut`. These are the standard library traits a container implements to hand out a fresh
iterator: an iterator keeps its position in itself, and a container must not.

```dz
pub trait Iterable {
    view type Iter : Iterate
    fn iter(&self) -> Iter in self@*
}
pub trait IterableMut {
    view type IterMut : Iterate
    fn iter_mut(&mut self) -> IterMut in self@*
}
```

`List` and `HashMap` implement both. A `HashMap`'s `Item` is `(&K, &V)`, so `for k, &v in
map`. A generic function can take `C: Iterable` and loop over it. (D-0051)

- `e` is bound from `Item`, read off the implementer.
- `advance` runs after the body on every completed pass, and `continue` jumps to it rather
  than past it, so a `continue` cannot spin forever.
- `break` leaves the whole construct.
- `get` takes `&mut self` (§8.5), so an iterator may hand out `&mut` items while `&` stays
  read-only all the way down (§5.2).

### `parallel for`

**`parallel for` runs its passes on every core**: `parallel for &mut e in enemies`, `parallel
for _, &mut p, &v in w.query<&mut Position, &Velocity>()`. The head is written as above, over
anything whose iterator implements `ParallelIterate`. Each pass gets an element no other pass
gets, the body may only read what it uses from outside the loop, and `break` and `return` are
errors (§22.3). `parallel for &u in units into totals` gives each thread a `totals` of its own and merges them at the
end. (D-0096, D-0120, D-0289)

## 10.5 `defer`

`defer` runs a statement when the scope it is written in ends:

```dz
fn upload(&mut self) {
    gl::bind_buffer(m_handle)
    defer gl::bind_buffer(0)
    // ...
}
```

The statement is a call, an assignment, or a block, `defer { … }`, which may declare what it needs.
A `let`, a declaration or another `defer` there is an error (`DZ0201`): nothing could use what it
names.

It runs among that scope's drops, in reverse order of declaration (§6.5): after the drops of
the locals declared after it, and before those of the locals declared before it. It runs on
every way out of the scope, including `return`, `break`, and an `or` clause that leaves.

**A `defer` runs to its end.** A `return`, an `or return`, or a `break` or `continue` of a loop
around the `defer`, is an error in it (`DZ0931`): it would replace what is already leaving the
scope, the value being returned included. A failure there is handled there, with `or ignore` or
`or { … }`. A loop written inside the `defer` is left as any other, and a closure inside it
returns. (D-0184)

**What a `return` hands over is the caller's before a `defer` runs.** After `return a`, a `defer` may
read the local `a`, and may not move it, replace it, or grow or free what it owns (`DZ0401`, §6.4).
It may write a plain field of it, which the caller does not see: the value returned is as the
`return` found it.

## 10.6 Casts

`as` converts a value to another type. The casts below are the language's own: they run no
code of a program's and never fail. Between any other two types, `x as T` calls the `As<T>`
the type of `x` implements.

```dz
x as i64            // numeric conversion, explicit, may truncate
p as ^u8            // pointer reinterpretation — `unsafe` (§5.2)
e as u16            // enum to its backing type
p as usize          // a pointer's address, for aligning or hashing
n as ^mut u8        // an address back to a pointer — `unsafe` (§5.2)
p as fn(i32) -> i32 // an address as a function, `dlsym`'s — `unsafe`
b as char           // a `u8` to the character it is; a wider integer is `char::from_u32(n)`
name as &cstr       // a type's own conversion: `String` implements `As<&cstr>`
```

**A reference is cast as what it refers to**, through as many references as there are: `ids[0] as i64`, of a
`List<&i32>`, is the number's, not that of where it is kept. (T-1527)

### Integers and characters

**An integer becomes a `char` only where it always is one.** A `char` is a Unicode scalar
value (§5.1), and `as` never fails. So `n as char` takes a `u8`, every value of which is one,
or a constant that is one, `0x41 as char`. A constant that is not, a surrogate `0xD800` or
`0x110000`, is refused, and so is any other integer (`DZ0511`). A wider integer goes through
`char::from_u32(n)`, a `char?` that is `none` for a surrogate or a value past `0x10FFFF`:
`char::from_u32(code) or '?'`. A `char` converts to any integer.

### Numbers

**A float converted to an integer drops its fraction**, toward zero. One outside the
integer's range **saturates**, at the type's `MIN` or `MAX`, and NaN becomes 0: `1e20 as i32`
is `2147483647`, `-1.5 as u8` is `0`. C leaves both undefined. (D-0094 point 5)

**An integer converted to a narrower one keeps its low bits**, in two's complement: `300 as
i8` is `44`, `-129 as i8` is `127`. C leaves the signed case to the compiler, and every
compiler Dazzle builds with does this.

**An `f64` too large for an `f32` becomes infinity**, and NaN stays NaN, as IEEE 754 says. C
compilers on IEEE hardware define it so.

### Pointers and functions

**A pointer reinterpreted with `as` reads the memory there as the type it now names**,
whatever was stored there (§16.5's `-fno-strict-aliasing`). That it is aligned for that type,
and holds a valid value of it, is for the `unsafe` block to vouch for.

**A pointer is no number but its address**, a `usize`: `p as i32` is `DZ0511`, for a `^i32` too. The number there is `p^`,
in `unsafe`. **A `^Trait` is made of a pointer to a type that implements the trait** (§7.6), or to an object of the
same trait, and of no other, an address or a `^void` included, since it holds that type's functions as well. The other way it is a
pointer to the object: `named as ^mut Unit`, in `unsafe`. (T-1527)

**C's own text is a pointer among them**: `text as ^void` takes a `^cstr` to any other pointer type,
in `unsafe`, as `^u8` goes to `^cstr`. A library that gives text for the caller to free, through a
function taking a `void *`, is called so: `sdl::SDL_free(text as ^mut void)`. A `&cstr` borrows, and
converts to no pointer. (D-0238)

**A function and an address convert in `unsafe`.** `p as fn(i32) -> i32` takes a raw pointer
as the function at that address, as a loader's result is: `dlsym`'s, `GetProcAddress`'s, or
SDL's `SDL_GL_GetProcAddress`. `f as ^void` is a function's address. Either is the
programmer's word that the address is that function, which no language can check, as `p as
^T` is for data. `p as (fn(i32) -> i32)?` gives `none` for a null address. A closure, `view
fn`, is not an address and converts to none of these. One function type becomes another
through `^void`, which is also how an `unsafe fn(…)` becomes a plain one (§5.4). (D-0160)

### A type's own conversion: `As<T>`

**A type says how it converts by implementing `std`'s `As<T>`**, `pub trait As<T> { fn
convert(&self) -> T }`, and `x as T` calls that `convert`:

```dz
pub struct Meters {
    pub v: f32
}

pub struct Feet {
    pub v: f32
}

impl As<Meters> for Feet {
    fn convert(&self) -> Meters { return Meters{ v: v * 0.3048 } }
}

on start() {
    let height = Feet{ v: 10 } as Meters
    println!("{}", height.v)

    let name = String("Dazzle")
    let text = name as &cstr         // `std`'s: a `String`'s text, as C takes it
    println!("{}", text)
}
```

- **The language's own cast always wins.** `n as i64` is never a call, and an enum's `e as
  i32` is its value even where the enum implements `As<i32>`. An `As<T>` is asked only where
  no cast above applies, and with none the cast is an error (`DZ0511`).
- **The value is borrowed, not moved**, as any `&self` method borrows its receiver, and a
  reference converts as what it refers to does. An untyped literal has the type a `let` would
  give it (§2.5), so `2.5 as Feet` asks `f64`.
- **The result may be kept**, by a `let`, a field or a `return`, unlike an argument's own
  conversion (§7.2). One that borrows is a view, tied to the value it came from as any
  method's result is (§6.7): `text` above ends when `name` changes, and a view of a temporary
  cannot be kept, `let c = make_name() as &cstr` being `DZ0407` (§6.5).
- **One `as` is one conversion.** `x as A as B` is two, both written.
- **A bound gives a generic body its `as`**: with `S: As<T>`, `s as T` for an `s: &S`. The
  numbers implement no `As`, their casts being the language's.
- A `static` may not start as one (§7.7), since it calls a method.

Where an `impl As<T>` may be written follows the orphan rule, which counts `T` (§7.6): `impl
As<Vec2> for b2::b2Vec2` belongs with `Vec2`. A conversion that should also happen on its
own, where an argument is passed, implements `ImplicitAs<T>` as well (§7.2), which requires
`As<T>`. (T-0088)

### What `as` does not do

**`as` never fails.** A conversion that can fail is a library function returning `T?`, or
marked `!->` when it has something to say about the failure, and not an `As`.
For the same reason there is no `as ref` for `^T` → `&T`: that conversion is an `or` clause
(§5.2), precisely because it is partial.

## 10.7 Blocks

**A block is a value where one is wanted**, as an `if`'s arm is (§10.1): its last
expression, after the statements before it have run.

```dz
let total = {
    let base = price * count
    base + base / 10
}
println!("{}", { let w = 3; w * w })
```

- **Its locals die at its end**, so the value is moved out of them, as `return` moves one:
  `{ let mut t = String::from(a); t.push_str(b); t }` hands `t` on without a copy. A
  reference into one of them is no value it can give: `{ let q = 4; &q }`, used after the
  block, is `DZ0413` (§6.7).
- **A block that ends in a statement has no value**; where one of a type is wanted, it is
  `DZ0501`, as is a last expression of another type.
- **A `{` that begins a statement is a block statement**, not a value: its last expression,
  if any, is a statement like the others. A block is a value only where an expression is
  read: after `=`, as an argument, as an operand.
- An `expr` macro's expansion is such a block (§12.1): its `let`s, then its value. (T-0626)

## 10.8 Statements that do nothing

**A statement must be able to do something** (T-0731). One whose value is worked out and
thrown away, with nothing in it that could have an effect, is `DZ0926`: it is a mistake,
whatever was meant.

```dz
draw            // DZ0926: names the function, does not call it; `draw()`
score == 10     // DZ0926: compares and drops the answer; `score = 10`?
p.x             // DZ0926
```

- **What does nothing** is a statement made only of literals, names, field reads, indexing,
  operators, casts, references (`&x`), ranges, literals of structs, arrays and tuples, and
  closures, with no call anywhere in it. An operator a type defines (§11.2) is read for its
  value, as everywhere else.
- **What may do something is never refused**: a call or a macro anywhere in it, an
  assignment, an `or`, a block, `unsafe`, `if` and `switch`, `return`, `break` and
  `continue`, and a read through a raw pointer,
  `p^`, which may be a device's register.
- **A block's last expression is such a statement** where the block's value is not wanted
  (§10.7): `if k { a }` as a statement does nothing with `a`.
- A discarded `T?` that does something, `find(xs, 3)`, is the warning of §9.7, and a
  fallible call not consumed its error; a statement that does nothing is this error alone.
