# 10. Statements and control flow

## 10.1 `if`

```dz
if x > 0 {
    ...
} else if x < 0 {
    ...
} else {
    ...
}
```

Parentheses around the condition are not used. Braces are mandatory. The condition must be
`bool` — there is no truthiness, and no pointer-to-bool conversion (`if p != null`).
`if let x = v { … }` takes the value out of a `T?`, a `^T` or a handle (`Rc`, `Weak`, `Box`) for
the first block (§9.4, §14.5).

**An `if` with an `else` is a value** when one is wanted, `let s = if k { a } else { b }`:
each block's last expression is its arm's value, and the arms agree on one type. An arm that
is an untyped literal takes the type of the others and must fit it, as a literal written with
that type must, so `if k { x } else { 300 }` with `x: u8` is `DZ0502`. Arms that disagree
where the value is used are `DZ0501`, at the arm that differs; where it is not, the `if` is a
statement and its arms may be anything. An arm that reads an element through `Index` gives the
element's value, as `let x = xs[i]` does (§11.2). A `switch`'s arms are joined the same way
(§10.3). `[DECIDED — D-0140]` (T-0493)

## 10.2 `while`

```dz
while running {
    ...
}
```

No `do`/`while`. `break` and `continue` accept an optional label:

```dz
outer: loop {
    for &e in entities {
        if e.id == target { break outer }
    }
}
```

Neither carries a value: a loop is a statement, so there is nothing for a value to become.
A result is assigned to a variable declared before the loop. `[DECIDED — §18.28]`

**`loop`** runs its body until a `break` leaves it or a `return` leaves the function, and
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

A `loop` that no `break` leaves — none written in it, and none naming its label from a loop
inside it — never ends but by `return`: nothing after it runs, and a function that promises
a value may end with it, as `next_token` does. A `while` may always end, whatever its
condition, so a function ending in `while true` still needs a `return` after it (`DZ0405`).
`[DECIDED — D-0102]`

`while true` is therefore a warning, `DZ0906`, with `loop` as its fix, which `dz fix` applies
and keeps a label: `outer: while true {` becomes `outer: loop {`.

`[PROPOSED]`

## 10.3 `switch`

```dz
switch state {
    case Idle          { ... }
    case Walking(w)    { speed = w.speed }
    case Falling(&mut f) { f.time += dt }      // writes into the union
    default            { ... }
}
```

- Exhaustive over unions and enums; a missing variant is an error listing which. `default`
  silences it, and the LSP offers a "fill in missing cases" action.
- No fallthrough. Ever. So `break` and `continue` inside an arm act on the enclosing loop —
  there is nothing in a `switch` to break out of.
- `case A, B { ... }` matches multiple variants when neither binds a payload.
- A payload binding holds the payload exactly as a `for` binding holds an element (§10.4):
  `case Walking(w)` is a copy that cannot be changed, `case Walking(&w)` a read-only
  reference, and `case Falling(&mut f)` a writable one, which needs the value switched on to
  be writable — a `let mut`, a `&mut` or a `^mut`. A payload that cannot be copied is bound
  with `&` or `&mut`. `[DECIDED — §18.43]`
- `switch` is also an expression when every arm yields the same type.
- Naming the same variant or value in two labels is an error: the later one could never
  match.

An integer, a `char`, a `bool` or a `&str` is matched against **constants** instead of
variants. A label is anything known while compiling — a literal, a `const`, or arithmetic
on those — of the subject's type, and there is no exhaustiveness requirement: with no
matching arm and no `default`, nothing runs. A float cannot be switched on, since it is never
matched exactly.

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

A bare name in a label means a variant when the subject is an enum or union, and a
constant otherwise, so `case Idle` and `case MAX` are written the same way.

## 10.4 `for`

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

**A range's bounds are evaluated once**, before the first pass, the start and then the end
(§7.2): `for i in 0..xs.len()` runs as many passes as `xs` had elements when the loop
began, whatever the body pushes, and `for i in 0..next()` calls `next()` once. A bound
that should be read again on every pass is a `while` loop's condition. `[DECIDED — D-0099]`

**A range with no end** counts up until the body leaves, by `break` or `return`:
`for i in 5.. { … }`. It counts to its type's largest value, and the step past it panics
(§9.8): there is no next number, and wrapping to the smallest would start the count again.
It is written only where its end is known: the head of a `for`, and a cut, `xs[5..]`, which ends
at the sequence's length (§11.2). Anywhere else, held in a `let`, passed to a function,
counted through `indexed()` or in a `parallel for`, it would be a value with no end to hold,
and it is refused (`DZ0913`). A range ends with its line: `let r = 3..` does not take the
next line for its end. `[DECIDED — T-0051]`

**How a binding holds its element** is written on the binding, as C++ writes `auto`,
`const auto&` and `auto&` — not on the sequence. `[DECIDED — §18.42]`

- **`e`** is a copy that cannot be changed, of an element that is plain data (§6.3). Writing
  `e.hp -= 1` would change a copy and nothing else, so it is an error, with a help pointing
  at `&mut e`. An element that is not plain — a `String`, a type with a `drop` — is never
  copied by a binding (`DZ0403`): refer to it with `&e`, and write `e.clone()` where a copy
  is wanted. Over an array the function owns, such a loop consumes the array instead
  (below). `[DECIDED — D-0106]`
- **`&e`** refers to the element, read-only. Nothing is copied.
- **`&mut e`** refers to the element and may change it: `e.hp -= 1`, or `e = 0` for a number,
  writes into the sequence (§5.2). The sequence must be writable — a `let mut` array, a
  `&mut` or `^mut` to one, a `[]mut T` — and an iterator must hand out `&mut` references
  (`DZ0507` otherwise).

`&e` and `&mut e` need an element that lives somewhere. An array, a slice and an iterator
whose `get` returns `&T` or `&mut T` provide one; a range's numbers, an iterator whose `get`
returns a value, and a consuming loop do not, and take only `e` (`DZ0549`). What an iterator's
`Item` is decides what its loops may ask for: a query that returns `&mut State` can be
written through, and one that returns `&State` cannot.

**A tuple element is taken apart by naming its parts**, without parentheses: `for id, &btn,
&mut state in query` over an `Item` of `(EntityId, &Button, &mut State)`. Each part takes its
own `&` or `&mut`. A part that is itself a reference refers to what it names; the other parts
live where the tuple does. The number of names must be the tuple's size (`DZ0549`), so several
names always mean the parts of one element and never anything else.

**A pass count** comes from `indexed()`: `for i, e in xs.indexed()` binds a `usize` counting
passes from zero, then the element with the same choice of `e`, `&e` or `&mut e`. In a loop's
head it works on anything `for` does: an array, a slice, a range, a container, an iterator.

Anywhere else **`indexed()` is a value**, of the standard library's **`Indexed<I>`**, an
iterator whose `Item` is `(usize, I::Item)`. A container has it as a method of `Iterable`,
`xs.indexed()`, which numbers a fresh `xs.iter()`; an iterator is numbered by handing it to
`Indexed`, `Indexed(it)`, which takes it by value: a plain one is copied and any other moves
in (§6.4), since a method takes its receiver only by reference (§7.3). So `let pairs =
xs.indexed()` can be kept, passed to a function that takes a `T: Iterate`, and looped over
later. A loop's head that names `indexed()` makes the same passes and binds the same values
as a loop over that `Indexed`, and in addition may write through `&mut e`, number an array or
a range, and number an iterator in place.

**Mapping and filtering** are values the same way: `xs.map(f)`, of `std`'s **`Map<I, U>`**,
hands out `f`'s result for each element, and `xs.filter(keep)`, of **`Filter<I>`**, the
elements `keep` returns `true` for, each a method of `Iterable` over a fresh `xs.iter()`.
`f` and `keep` are `view fn`s, so a closure that reads the locals around it is what is
usually passed: `for e in enemies.filter(fn(e) { return e.hp > floor }) { … }`. `U` is what
the closure returns (§7.8). An iterator, or another adaptor, is mapped or filtered by handing
it to `Map(it, f)` or `Filter(it, keep)`: `Map(xs.filter(alive), fn(e) { return e.id })`.
Each is a view of the container and the closure (§6.7). An element `keep` keeps is asked of
the iterator again when it is handed out, so a `Filter` over a `Map` calls `f` twice for it.
`[DECIDED — T-0432, r214]`

**Consuming.** `for e in entities` over an array the function owns — a local, a by-value
parameter, a field of either — whose elements are not plain moves each element out into
`e` and leaves `entities` moved-from (§6.4): a value used by value moves, and the loop uses
the array so. It is the one way to take such elements by value. A loop over an iterator moves
the iterator into it. `[DECIDED — D-0106]`

`for e in xs` desugars to the three `Iterate` methods, with the iterator in a scope of its
own so the loop variable may shadow anything outside it:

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
`&mut` — the standard library traits a container implements to hand out a fresh iterator, since an
iterator keeps its position in itself and a container must not:

```dz
pub trait Iterable {
    type Iter : Iterate
    fn iter(&self) -> Iter
}
pub trait IterableMut {
    type IterMut : Iterate
    fn iter_mut(&mut self) -> IterMut
}
```

`List` and `HashMap` implement both — a `HashMap`'s `Item` is `(&K, &V)`, so `for k, &v in
map` — and a generic function can take `C: Iterable` and loop over it. `[DECIDED — §18.51]`

`e` is bound from `Item`, read off the implementer. `advance` runs after the body on every
completed pass, and `continue` jumps to it rather than past it, so a `continue` cannot spin
forever. `break` leaves the whole construct. `get` takes `&mut self` (§8.5), so an
iterator may hand out `&mut` items while `&` stays read-only all the way down (§5.2).

**`parallel for` runs its passes on every core**: `parallel for &mut e in enemies`,
`parallel for _, &mut p, &v in w.query<&mut Position, &Velocity>()`. The head is written as
here, over anything whose iterator implements `ParallelIterate`; each pass gets an element no
other pass gets, the body may only read what it uses from outside the loop, and `break` and
`return` are errors (§22.3). `[DECIDED — D-0096, D-0120]`

## 10.5 `defer`

```dz
fn upload(&mut self) {
    gl::bind_buffer(m_handle)
    defer gl::bind_buffer(0)
    // ...
}
```

Runs at scope exit, among that scope's drops, in reverse order of declaration (§6.5): after
the drops of the locals declared after it, and before those of the locals declared before
it. Runs on every exit path including `return`, `break`, and a diverging `or` clause.

## 10.6 Casts

```dz
x as i64            // numeric conversion, explicit, may truncate
p as ^u8            // pointer reinterpretation — `unsafe` (§5.2)
e as u16            // enum to its backing type
p as usize          // a pointer's address, for aligning or hashing
n as ^mut u8        // an address back to a pointer — `unsafe` (§5.2)
p as fn(i32) -> i32 // an address as a function, `dlsym`'s — `unsafe`
b as char           // a `u8` to the character it is; a wider integer is `char::from_u32(n)`
```

**An integer becomes a `char` only where it always is one.** A `char` is a Unicode scalar
value (§5.1), and `as` never fails, so `n as char` takes a `u8`, every value of which is
one, or a constant that is one, `0x41 as char`; a constant that is not, a surrogate
`0xD800` or `0x110000`, is refused, and so is any other integer (`DZ0511`). A wider
integer goes through `char::from_u32(n)`, a `char?` that is `none` for a surrogate or a
value past `0x10FFFF`: `char::from_u32(code) or '?'`. A `char` converts to any integer.
`[DECIDED — T-0394, the user's call, 2026-12-05]`

A float converted to an integer drops its fraction, toward zero. One outside the integer's
range **saturates**, at the type's `MIN` or `MAX`, and NaN becomes 0: `1e20 as i32` is
`2147483647`, `-1.5 as u8` is `0`. C leaves both undefined. `[DECIDED — D-0094 point 5]`

An integer converted to a narrower one keeps its low bits, in two's complement: `300 as i8`
is `44`, `-129 as i8` is `127`. C leaves the signed case to the compiler, and every
compiler Dazzle builds with does this. An `f64` too large for an `f32` becomes infinity, and
NaN stays NaN, as IEEE 754 says; C compilers on IEEE hardware define it so. A pointer reinterpreted with `as` reads the memory there as the type it now
names, whatever was stored (§16.5's `-fno-strict-aliasing`); that it is aligned for that
type, and holds a valid value of it, is the `unsafe` block's to vouch for. (T-0133)

**A function and an address convert in `unsafe`.** `p as fn(i32) -> i32` takes a raw
pointer as the function at that address, as a loader's result is, `dlsym`'s,
`GetProcAddress`'s or SDL's `SDL_GL_GetProcAddress`; `f as ^void` is a function's address.
Either is the programmer's word that the address is that function, which no language can
check, as `p as ^T` is for data. `p as (fn(i32) -> i32)?` gives `none` for a null address.
A closure, `view fn`, is not an address and converts to none of them; one function type
becomes another through `^void`. `[DECIDED — D-0160]`

`as` never invokes user code and never fails. Fallible conversions are library functions
returning `T?`, or marked `!->` when they have something to say about the failure. `as`
never fails, so there is deliberately no `as ref` for `^T` → `&T`; that conversion is an
`or` clause (§5.2) precisely because it is partial.
