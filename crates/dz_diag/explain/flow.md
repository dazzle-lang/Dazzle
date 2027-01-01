# Ownership and flow, DZ04xx

A value that owns something — a `String`, a `List`, a struct with a `drop` — has one owner.
Using it by value — `let b = a`, passing it, returning it, storing it — hands it on and
leaves `a` reset; nothing is copied unless the copy is written, `a.clone()`. Plain
data, such as an `i32` or a `Vec3`, copies by itself (spec §6, D-0106).

## DZ0401

After a value moves, its old place holds nothing — it has been reset — so reading
it is almost certainly a mistake. The analysis follows every path: a value moved on one
branch is moved where the branches meet. The second label points at the move. Use the value
before it moves, or move a copy of it: where nothing wrote the move, the fix writes
`.clone()` there.

```dz
on start() {
    let name = String("hero")
    let kept = name
    println!("{} {}", kept, name)
}
```

```dz
on start() {
    let name = String("hero")
    let kept = name.clone()
    println!("{} {}", kept, name)
}
```

## DZ0402

A move resets its source to its defaults, so it needs a place the function owns. Behind a
`&` or a `^`, in a `static` or in an element of a container, the value belongs to someone
else, who would find it reset. Reading a value that is not plain data there by value is
such a move; write `.clone()` for a copy, which the fix does, or take ownership by value.
Behind a `&mut`, `take(&mut x)` moves the value out and leaves `x` at its defaults, and
`replace(&mut x, v)` puts `v` in its place (D-0141).

```dz
struct Named {
    pub name: String
}

fn steal(n: &Named) -> String {
    return n.name
}

on start() {
    let n = Named{ name: String("hero") }
    println!("{}", steal(&n))
}
```

```dz
struct Named {
    pub name: String
}

fn copied(n: &Named) -> String {
    return n.name.clone()
}

on start() {
    let n = Named{ name: String("hero") }
    println!("{}", copied(&n))
}
```

## DZ0403

A value that owns something is copied only by `a.clone()`, and only when its type is
`Clone` (spec §6.3, D-0106): plain data is `Clone` by its shape, and a type that owns
something by an `impl Clone`. One that is neither — a type with a `drop` and no `clone`, or a
`T` with no `Clone` bound — cannot be copied at all, so asking for a copy of it is this
error. Hand the value on instead, which moves it, or give the type an `impl Clone`. A `for`,
`if let` or `case` binding that would copy such a value is the same mistake: refer to it
with `&e`.

```dz
struct Ticket {
    pub id: i32
}

impl Drop for Ticket {
    fn drop(&mut self) {
        println!("ticket {} released", id)
    }
}

fn redeem(t: Ticket) {
    println!("{}", t.id)
}

on start() {
    let t = Ticket{ id: 7 }
    redeem(t.clone())
}
```

```dz
struct Ticket {
    pub id: i32
}

impl Drop for Ticket {
    fn drop(&mut self) {
        println!("ticket {} released", id)
    }
}

fn redeem(t: Ticket) {
    println!("{}", t.id)
}

on start() {
    let t = Ticket{ id: 7 }
    redeem(t)
}
```

## DZ0404

Moves are tracked per field, so moving `h.a` out leaves `h.b` usable — but `h` as a whole is
then missing a part, and cannot be read, passed or moved as one value.

```dz
struct Pair {
    pub a: String
    pub b: String
}

fn keep(p: Pair) {
    println!("{}", p.b)
}

on start() {
    let p = Pair{ a: String("a"), b: String("b") }
    let first = p.a
    keep(p)
    println!("{}", first)
}
```

```dz
struct Pair {
    pub a: String
    pub b: String
}

fn keep(p: Pair) {
    println!("{}", p.b)
}

on start() {
    let p = Pair{ a: String("a"), b: String("b") }
    let second = p.b
    let first = p.a
    println!("{} {}", first, second)
}
```

## DZ0405

A function that returns a value must return one on every path. The label is on the end of
the function a path can reach without a `return`.

```dz
fn sign(n: i32) -> i32 {
    if n > 0 {
        return 1
    }
    if n < 0 {
        return -1
    }
}

on start() {
    println!("{}", sign(3))
}
```

```dz
fn sign(n: i32) -> i32 {
    if n > 0 {
        return 1
    }
    if n < 0 {
        return -1
    }
    return 0
}

on start() {
    println!("{}", sign(3))
}
```

## DZ0406

A warning for a local or parameter that nothing reads, or one assigned and never read
after. A leading `_` says it is unused on purpose; `dz fix` adds one.

```dz
on start() {
    let spare = 3
    println!("{}", 1)
}
```

```dz
on start() {
    let _spare = 3
    println!("{}", 1)
}
```

## DZ0407

A temporary — a value built in the middle of a statement and not bound to a name — is
dropped when the statement ends (spec §6.5). A view taken from one — a `str`, `cstr`, slice,
reference or pointer — may be passed to a call in that same statement, but keeping it in a
`let` would leave it pointing at freed memory. Bind the owner first.

```dz
fn text_len(c: &cstr) -> usize {
    return (c as &str).byte_len
}

on start() {
    let name: &str = "hero"
    let c = String(name).as_cstr()
    println!("{}", text_len(c))
}
```

```dz
fn text_len(c: &cstr) -> usize {
    return (c as &str).byte_len
}

on start() {
    let name: &str = "hero"
    let owned = String(name)
    let c = owned.as_cstr()
    println!("{}", text_len(c))
}
```

## DZ0411

A struct has one destructor and one copy: two `impl Drop` or two `impl Clone` for it would
leave the compiler to choose.

```dz
struct Handle {
    pub id: i32
}

impl Drop for Handle {
    fn drop(&mut self) {}
}

impl Drop for Handle {
    fn drop(&mut self) {}
}

on start() {
    let h = Handle{ id: 1 }
    println!("{}", h.id)
}
```

```dz
struct Handle {
    pub id: i32
}

impl Drop for Handle {
    fn drop(&mut self) {}
}

on start() {
    let h = Handle{ id: 1 }
    println!("{}", h.id)
}
```

## DZ0412

An `own` field declares that the struct is responsible for releasing what it points at
(spec §6.5, D-0004), so the struct needs an `impl Drop` that does.

```dz
struct Window {
    m_handle: own ^mut u8 = null    // what a C library's create_window returned
    pub width: i32

    pub Window(width: i32) {
        self.width = width
    }
}

on start() {
    let w = Window(640)
    println!("{}", w.width)
}
```

```dz
struct Window {
    m_handle: own ^mut u8 = null    // what a C library's create_window returned
    pub width: i32

    pub Window(width: i32) {
        self.width = width
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        destroy_window(m_handle)
    }
}

// Stands in for the C library's own, which a real program imports from its header.
fn destroy_window(handle: ^mut u8) {
    let _ = handle
}

on start() {
    let w = Window(640)
    println!("{}", w.width)
}
```

## DZ0413

A reference, pointer or view points into some memory, its tie, and stays valid only while
that memory does (spec §6.7). A call that can grow, shrink or free it — `push` on the list a
reference points into, whose `kills` clause says so — ends every reference into it, and so
does writing, moving or dropping what owns it. Using one afterwards would read memory that
has moved. Use it before, or get it again after. Returning a view of a local, or of a
parameter taken by value, is the same mistake: it dies as the function returns. So does a
closure that captured anything, `self` or a field of it too, since what it captured is kept in
the function it is written in (spec §7.8): pass it down, or return one that captures nothing. So is a
loop that grows the container it walks: each element, and the loop's own next pass, points
into memory the call moved; `break` right after the call, or make the change once the loop
is over.

A function's result with no `in` is tied to its whole input: `hero_mut(&mut self) -> &mut
Actor` gives a hero that a kill of anything in the world ends. Where that is the reason,
the help names the clause to write on that function, `in self.actors@items`.

A `kills` clause is the most a function may kill, and a long one is written as the whole
parameter, `kills self`. So a reference can die at a call whose body never touches its
memory. Where that is the reason, the help names the narrower clause to write on that
function, and on the functions it calls that say more than they kill too; the editor offers
the edit.

```dz
on start() {
    let mut scores = List<i32>()
    scores.push(10)
    let first = scores.first() or return
    scores.push(20)
    println!("{}", first)
}
```

```dz
on start() {
    let mut scores = List<i32>()
    scores.push(10)
    scores.push(20)
    let first = scores.first() or return
    println!("{}", first)
}
```

## DZ0414

A function returning a reference says where it points with `in`, and a caller keeps the
result only as long as that memory lives (spec §6.7). Returning a view of something else
breaks that promise: the caller would keep it past a kill it was never told about.

```dz
pub struct Team {
    pub names: List<String>
    pub coach: String
}

fn first_name(t: &Team) -> &str in t.names[*] {
    return t.coach.as_str()
}

on start() {
    let t = Team{ names: List<String>(), coach: String("Kim") }
    println!("{}", first_name(&t))
}
```

```dz
pub struct Team {
    pub names: List<String>
    pub coach: String
}

fn coach_name(t: &Team) -> &str in t.coach@text {
    return t.coach.as_str()
}

on start() {
    let t = Team{ names: List<String>(), coach: String("Kim") }
    println!("{}", coach_name(&t))
}
```

## DZ0415

Every function says in its signature what it may kill, so a caller knows which of its
references survive the call without reading the body (spec §6.7). The clause is the most
the function may kill: it may say more than the body does, a promise a `pub` function keeps
room in, but never less. A body that kills what its `kills` clause leaves out is an error
where it kills; `dz fix` writes the clause the body needs, keeping any path already written.
Once that clause would list four paths under one parameter, it names the parameter instead,
`kills self`: shorter to read, and unchanged when the type gains a field.

```dz
fn fill(xs: &mut List<i32>) {
    xs.push(1)
}

on start() {
    let mut xs = List<i32>()
    fill(&mut xs)
    println!("{}", xs.len())
}
```

```dz
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

on start() {
    let mut xs = List<i32>()
    fill(&mut xs)
    println!("{}", xs.len())
}
```

## DZ0418

`or` turns a pointer into a reference safely only when the pointer has a tie: it was made
from a place (`&mut world.players[0]`), or a safe call returned it with `in`, or elided to its
one view input (spec 5.2, 6.7). A pointer parameter, a pointer field with no tie, a cast or
C's pointer has none: it may point at memory already gone, aliasing a reference the checker
sees, and nothing here can tell. The conversion is then the programmer's word, written in
`unsafe { … }`, which an editor offers to do.

```dz
pub struct World {
    pub hp: i32 = 0
}

fn hurt(p: ^mut World) {
    let w = p or return
    w.hp -= 1
}

on start() {
    let mut world = World{}
    hurt(&mut world)
    println!("{}", world.hp)
}
```

```dz
pub struct World {
    pub hp: i32 = 0
}

fn hurt(p: ^mut World) {
    let w = unsafe { p or return }
    w.hp -= 1
}

on start() {
    let mut world = World{}
    hurt(&mut world)
    println!("{}", world.hp)
}
```

## DZ0419

A function's result tie is a promise its callers rely on: they turn a pointer it returns
into a reference safely (`DZ0418` does not ask them for `unsafe`), because the body is held
to the tie. Returning a pointer whose tie is unknown — read from a field with no tie, or
cast — under that promise would launder an untied pointer into a tied one (spec 6.7). The
body vouches for it in `unsafe { … }` instead, or returns what its `in` names.

```dz
pub struct World {
    pub hp: i32 = 0
}

pub struct Ctx {
    pub world: ^mut World = null
}

fn world_of(ctx: &Ctx) -> ^mut World in ctx {
    return ctx.world
}

on start() {
    let mut world = World{}
    let ctx = Ctx{ world: &mut world }
    let w = world_of(&ctx) or return
    println!("{}", w.hp)
}
```

```dz
pub struct World {
    pub hp: i32 = 0
}

pub struct Ctx {
    pub world: ^mut World = null
}

fn world_of(ctx: &Ctx) -> ^mut World in ctx {
    return unsafe { ctx.world }
}

on start() {
    let mut world = World{}
    let ctx = Ctx{ world: &mut world }
    let w = world_of(&ctx) or return
    println!("{}", w.hp)
}
```

## DZ0420

A function is checked once, for every caller, with its parameters taken as separate places.
Inside `append_copy` below, `dst` and `src` are two lists, so growing `dst` cannot touch what
`src` walks. A caller passing one list as both breaks that: the first `push` moves the array
`src` is walking, and the rest of the copies are read from freed memory (spec 6.7). So at a
call, memory the clause kills may be reached through the argument the clause names it by,
and no other: not by one pointing at what owns it, as `&ys` does, nor by a second argument
naming the same kill. Two arguments may still share memory the call does not kill, or
memory that cannot die, such as an `i32` field.

```dz
fn append_copy(dst: &mut List<String>, src: &List<String>) kills dst@items {
    for &s in src {
        dst.push(String(s.as_str()))
    }
}

on start() {
    let mut ys = List<String>()
    ys.push(String("a"))
    append_copy(&mut ys, &ys)
    println!("{}", ys.len())
}
```

```dz
fn append_copy(dst: &mut List<String>, src: &List<String>) kills dst@items {
    for &s in src {
        dst.push(String(s.as_str()))
    }
}

on start() {
    let mut ys = List<String>()
    ys.push(String("a"))
    let copy = ys.clone()
    append_copy(&mut ys, &copy)
    println!("{}", ys.len())
}
```

## DZ0421

The compiler places each value's memory, in a region or on the heap, and a caller places
what it lends by the signatures of the functions it lends it to (D-0097). So a function
that hands what one input owns to another says so, `sends from[*] to store`, and one that
returns what an input owns says the result lives in that input's home, `-> T in xs@home`.
A body that does either without saying so could leave the memory where the caller put it,
while the value now lives somewhere that outlasts it. `dz fix` writes the clause.

```dz
struct Store {
    pub names: List<String>
}

fn give(from: &mut List<String>, store: &mut Store) kills from@items, from[*], store.names@items {
    let s = from.pop() or return
    store.names.push(s)
}

on start() {
    let mut store = Store{ names: List<String>() }
    let mut names = List<String>()
    names.push(String::from("one"))
    give(&mut names, &mut store)
}
```

```dz
struct Store {
    pub names: List<String>
}

fn give(from: &mut List<String>, store: &mut Store) kills from@items, from[*], store.names@items sends from[*] to store {
    let s = from.pop() or return
    store.names.push(s)
}

on start() {
    let mut store = Store{ names: List<String>() }
    let mut names = List<String>()
    names.push(String::from("one"))
    give(&mut names, &mut store)
}
```

## DZ0422

A `sends` clause, and a result's `in x@home`, say exactly where memory goes, as a `kills`
clause says exactly what dies (D-0097). One the body never does would make every caller
place memory further out than it goes: a list it lends kept off its region for nothing, a
result kept where an input lives though it is built fresh. Remove what the body does not
do; `dz fix` writes the clause it needs.

```dz
fn label(xs: &mut List<String>) -> String in xs@home {
    return format!("{} names", xs.len())
}

on start() {
    let mut names = List<String>()
    println!("{}", label(&mut names))
}
```

```dz
fn label(xs: &mut List<String>) -> String {
    return format!("{} names", xs.len())
}

on start() {
    let mut names = List<String>()
    println!("{}", label(&mut names))
}
```

## DZ0423

`move(x)` was how a value was moved; it is not written any more (D-0106). A value that is
not plain data moves wherever it is used by value — bound, passed, returned, stored — and
plain data copies, so `move(x)` is `x`, and a consuming loop is `for r in rs`. A copy of a
value that owns something is written `x.clone()`. `dz fix` removes every `move(…)`.

```dz
on start() {
    let a = String("text")
    let b = move(a)
    println!("{}", b)
}
```

```dz
on start() {
    let a = String("text")
    let b = a
    println!("{}", b)
}
```

## DZ0424

The calls of `parallel { … }` run at the same time, so a place one of them writes is touched
by no other (spec §22.3). A call writes what it is lent as `&mut`, what its `&mut self`
receiver is, and what is moved into it, which is gone before any call starts, since every
argument is evaluated first. Two reads beside each other are fine, and so are two writes to
separate places: two fields, or two elements whose indices are known to differ. Give each
call memory of its own, or call the two one after the other.

```dz
fn physics(positions: &mut List<i32>) kills positions@items {
    positions.clear()
}

fn render(positions: &List<i32>) {
    println!("{}", positions.len())
}

on start() {
    let mut positions = List<i32>()
    parallel {
        physics(&mut positions)
        render(&positions)
    }
}
```

```dz
fn physics(positions: &mut List<i32>) kills positions@items {
    positions.clear()
}

fn render(positions: &List<i32>) {
    println!("{}", positions.len())
}

on start() {
    let mut positions = List<i32>()
    let last_frame = positions.clone()
    parallel {
        physics(&mut positions)
        render(&last_frame)
    }
}
```

## DZ0425

A function that lets another thread write what a parameter reaches, by giving it to a call
in a `parallel` block, to the passes of a `parallel for`, or to a function that `lends` it,
says so with `lends` (spec §22.12). Its callers read the clause twice: they keep that argument
apart from the others (DZ0434), since the function is checked with its parameters taken as
separate; and where that thread may grow the memory, they put it on the heap rather than in a
region used by one thread at a time (§14.6). `dz fix` writes it, and a caller that passes the
parameter on says it too.

```dz
struct World {
    pub a: List<i32>
    pub b: List<i32>
}

fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

fn frame(w: &mut World) kills w.a@items, w.b@items {
    parallel {
        fill(&mut w.a)
        fill(&mut w.b)
    }
}

on start() {
    let mut w = World{ a: List<i32>(), b: List<i32>() }
    frame(&mut w)
}
```

```dz
struct World {
    pub a: List<i32>
    pub b: List<i32>
}

fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

fn frame(w: &mut World) kills w.a@items, w.b@items lends w {
    parallel {
        fill(&mut w.a)
        fill(&mut w.b)
    }
}

on start() {
    let mut w = World{ a: List<i32>(), b: List<i32>() }
    frame(&mut w)
}
```

## DZ0426

`lends` makes every caller keep what it gives apart from its other arguments, and put on the
heap what may grow, so it names exactly the parameters another thread writes while the function
runs (spec §22.12). One the body never gives to a `parallel` block or loop, or to a function
that `lends` it, needs none. `dz fix` narrows the clause.

```dz
fn bump(n: &mut i32) {
    n += 1
}

fn twice(a: &mut i32, b: &mut i32, c: &mut i32) lends a, b, c {
    parallel {
        bump(a)
        bump(b)
    }
    c += 1
}

on start() {
    let mut a = 0
    let mut b = 0
    let mut c = 0
    twice(&mut a, &mut b, &mut c)
}
```

```dz
fn bump(n: &mut i32) {
    n += 1
}

fn twice(a: &mut i32, b: &mut i32, c: &mut i32) lends a, b {
    parallel {
        bump(a)
        bump(b)
    }
    c += 1
}

on start() {
    let mut a = 0
    let mut b = 0
    let mut c = 0
    twice(&mut a, &mut b, &mut c)
}
```

## DZ0427

`lends` names a whole parameter through which the function can change its caller's memory:
a `&mut` one, `&mut self`, or a view taken by value (spec §22.12). Its callers place that
parameter, never a part of it, and what is lent as `&` is only read, so another thread cannot
grow it. A static is never lent: a call in a `parallel` block cannot touch a plain one.

```dz
fn count(xs: &List<i32>) lends xs {
    println!("{}", xs.len())
}

on start() {
    let xs = List<i32>()
    count(&xs)
}
```

```dz
fn count(xs: &List<i32>) {
    println!("{}", xs.len())
}

on start() {
    let xs = List<i32>()
    count(&xs)
}
```

## DZ0428

A call through a function value puts what it gives on the heap, and keeps its arguments
apart, by the `lends` of the value's type (spec §22.12). So a function that lends a parameter
fits only a function type that says `lends` for it too. Name it in the type.

```dz
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

fn both(a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b {
    parallel {
        fill(a)
        fill(b)
    }
}

on start() {
    let f: fn(a: &mut List<i32>, b: &mut List<i32>) kills (a@items, b@items) = both
    let mut a = List<i32>()
    let mut b = List<i32>()
    f(&mut a, &mut b)
}
```

```dz
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

fn both(a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b {
    parallel {
        fill(a)
        fill(b)
    }
}

on start() {
    let f: fn(a: &mut List<i32>, b: &mut List<i32>) kills (a@items, b@items) lends (a, b) = both
    let mut a = List<i32>()
    let mut b = List<i32>()
    f(&mut a, &mut b)
}
```

## DZ0429

A call through a trait, or through a base's `virtual` method, places what it gives by that
method's clause, so an implementation or an override lends only what the method it
implements says it may (spec §22.12). Write the same `lends` on the trait's method.

```dz
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

trait Grows {
    fn grow(&mut self, a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items
}

impl Grows for u8 {
    fn grow(&mut self, a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b {
        parallel {
            fill(a)
            fill(b)
        }
    }
}

on start() {
    let mut s: u8 = 0
    let mut a = List<i32>()
    let mut b = List<i32>()
    s.grow(&mut a, &mut b)
}
```

```dz
fn fill(xs: &mut List<i32>) kills xs@items {
    xs.push(1)
}

trait Grows {
    fn grow(&mut self, a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b
}

impl Grows for u8 {
    fn grow(&mut self, a: &mut List<i32>, b: &mut List<i32>) kills a@items, b@items lends a, b {
        parallel {
            fill(a)
            fill(b)
        }
    }
}

on start() {
    let mut s: u8 = 0
    let mut a = List<i32>()
    let mut b = List<i32>()
    s.grow(&mut a, &mut b)
}
```

## DZ0430

The passes of a `parallel for` run at the same time on several threads, and whatever the body
uses from outside the loop is reached by every one of them. Each pass may write the element it
is given; anything else it may only read. A total is kept in the elements and summed after the
loop, or kept in an atomic.

The elements may not be `&mut`s, nor hold one: a `List<&mut Unit>` may hold one `Unit` twice, and
two passes would write it. Loop over the values themselves.

```dz
on start() {
    let mut xs = [1, 2, 3, 4]
    let mut total = 0
    parallel for &mut x in xs {
        x *= 2
        total += x
    }
    println!("{}", total)
}
```

```dz
on start() {
    let mut xs = [1, 2, 3, 4]
    parallel for &mut x in xs {
        x *= 2
    }
    let mut total = 0
    for &x in xs {
        total += x
    }
    println!("{}", total)
}
```

## DZ0431

Every pass of a `parallel for` is already running when one of them would `break` or `return`,
and nothing can stop the others part-way, so a pass ends only at the end of the body or by
`continue`, which ends that pass alone. A loop inside a pass may still `break` out of itself.
A search that stops at the first match is a plain `for`.

```dz
on start() {
    let mut xs = [1, 2, 3, 4]
    parallel for &mut x in xs {
        if x > 2 {
            break
        }
        x += 1
    }
}
```

```dz
on start() {
    let mut xs = [1, 2, 3, 4]
    parallel for &mut x in xs {
        if x > 2 {
            continue
        }
        x += 1
    }
}
```

## DZ0432

A `parallel for` cuts its passes into one range per thread, so it needs to know how many there
are and to start each range without walking the ones before it: a range, an array, a slice, or
an iterator that implements `ParallelIterate`, as a `List`'s does. A `HashMap` is walked one
bucket after another, so it is looped over with a plain `for`.

```dz
on start() {
    let mut ages = HashMap<i32, i32>()
    ages.insert(1, 30)
    parallel for _, &mut age in ages {
        age += 1
    }
}
```

```dz
on start() {
    let mut ages = List<i32>()
    ages.push(30)
    parallel for &mut age in ages {
        age += 1
    }
}
```

## DZ0433

When the passes of a `parallel for` write their elements, the container those elements are
in is being written by every thread at once. A pass reaches it only through the element it is
given: reading another element, or the container as a whole, may read what another pass is
writing at that moment, under its own name or another: a reference to it, a slice of it, a view
struct viewing it. What the loop needs from the container is copied out before the loop: on a
`List`, `xs[0]` is a reference to the element, so the copy names its type.

```dz
on start() {
    let mut xs = List<i32>()
    xs.push(1)
    xs.push(2)
    parallel for &mut x in xs {
        x += xs[0]
    }
}
```

```dz
on start() {
    let mut xs = List<i32>()
    xs.push(1)
    xs.push(2)
    let first: i32 = xs[0]
    parallel for &mut x in xs {
        x += first
    }
}
```

## DZ0434

A function that `lends` a parameter lets another thread write what it reaches while the
function runs, and is checked once, for every caller, with its parameters taken as separate
(spec §22.3, §22.12). So a call may give it nothing else that reaches the same memory: the
same value twice, a value and a field of it, two elements that may be one, or a value inside an
`Rc` beside an `Rc` that may hold it (§14.5). One thread would write what the other reads. Give
it something apart, or a copy.

```dz
fn bump(n: &mut i64) {
    n += 1
}

fn read(n: &i64, out: &mut i64) {
    out = n
}

fn both(a: &mut i64, b: &i64, out: &mut i64) lends a, out {
    parallel {
        bump(a)
        read(b, out)
    }
}

on start() {
    let mut x: i64 = 0
    let mut out: i64 = 0
    both(&mut x, &x, &mut out)
}
```

```dz
fn bump(n: &mut i64) {
    n += 1
}

fn read(n: &i64, out: &mut i64) {
    out = n
}

fn both(a: &mut i64, b: &i64, out: &mut i64) lends a, out {
    parallel {
        bump(a)
        read(b, out)
    }
}

on start() {
    let mut x: i64 = 0
    let y = x
    let mut out: i64 = 0
    both(&mut x, &y, &mut out)
}
```

## DZ0436

Safe code is checked so that no view outlives what it points into (spec §6.7). Where the check
meets a shape it does not model, a view whose provenance it lost or a call whose kill it
cannot place, it refuses the code rather than accept it unchecked, since that is where a use
of freed memory would pass unseen. Write it another way: keep the value itself, or the
owner and an index into it, in place of the view. Or put it in `unsafe { … }` if you vouch for
it. Calls into C and C++ are the recipe's to vouch for, and are not refused.

No example: every shape the corpus and the examples use is modeled, so this is the check's
backstop; T-0275 lists what it guards.

## DZ0438

A closure captures by reference what its body uses (spec §7.8), so it is a view of each of
them, and a kill of any of them would end the closure while it runs: pushing onto a captured
list may move the list's elements, and a reference the closure or its caller holds into them
would point at freed memory. So a closure kills nothing it captured. A write that kills
nothing, `total += x`, is fine; to collect into a list, do it after the call, or pass the
list to the function that takes the closure and let it push.

```dz
fn each(xs: &List<i32>, f: view fn(i32)) {
    for x in xs {
        f(x)
    }
}

on start() {
    let mut xs = List<i32>()
    xs.push(1)
    let mut ys = List<i32>()
    each(&xs, fn(x) { ys.push(x) })
}
```

```dz
fn each(xs: &List<i32>, f: view fn(i32)) {
    for x in xs {
        f(x)
    }
}

on start() {
    let mut xs = List<i32>()
    xs.push(1)
    let mut total = 0
    each(&xs, fn(x) { total += x })
    println!("{}", total)
}
```

## DZ0439

A result that points, or holds something that does, says where with `in` (spec §6.7,
D-0155). A caller keeps the result for as long as what it points into lives, and reads where
that is from the signature alone. The narrowest place is the most useful one: a result `in
w.hero` lives on when something else in `w` changes. `dz fix` writes the narrowest place the
body returns from. A method with no body, a `virtual` one or a trait's default gets `in
self@*`, anywhere under `self`, because what implements or overrides it shares the clause.
A function type says it too, naming its parameter, `fn(w: &World) -> &i32 in w@*`, and every
function stored in it is held to that place.

```dz
struct World {
    pub hero: i32 = 0
    pub score: i32 = 0
}

fn hero_of(w: &mut World) -> &mut i32 {
    return &mut w.hero
}

on start() {
    let mut w = World{}
    let h = hero_of(&mut w)
    h += 1
}
```

```dz
struct World {
    pub hero: i32 = 0
    pub score: i32 = 0
}

fn hero_of(w: &mut World) -> &mut i32 in w.hero {
    return &mut w.hero
}

on start() {
    let mut w = World{}
    let h = hero_of(&mut w)
    w.score += 1
    h += 1
}
```

## DZ0440

A value is dropped once, whole, and never after it is moved (spec §6.5). A type with a
`drop` of its own gets the whole value in that `drop`, so a field moved out of it would
leave the `drop` a value missing a part. Take the field with `take(&mut …)`, which leaves its
defaults in its place, or `replace(&mut …, value)`, and the value stays whole. A struct with
no `drop` of its own lends its fields out freely: each field is dropped on its own, and the
one moved out is not. Rust's rule is the same (E0509).

```dz
struct Log {
    pub id: i32
}

impl Drop for Log {
    fn drop(&mut self) {
        println!("closing log {}", id)
    }
}

struct Session {
    pub log: Log
}

impl Drop for Session {
    fn drop(&mut self) {
        println!("ending session with log {}", log.id)
    }
}

on start() {
    let s = Session{ log: Log{ id: 1 } }
    let kept = s.log
    println!("{}", kept.id)
}
```

```dz
struct Log {
    pub id: i32
}

impl Drop for Log {
    fn drop(&mut self) {
        println!("closing log {}", id)
    }
}

struct Session {
    pub log: Log
}

impl Drop for Session {
    fn drop(&mut self) {
        println!("ending session with log {}", log.id)
    }
}

on start() {
    let mut s = Session{ log: Log{ id: 1 } }
    let kept = take(&mut s.log)
    println!("{}", kept.id)
}
```

## DZ0437

A `#[no_heap]` function allocates on the heap, itself or in something it calls (spec §14.6,
D-0144). Placement decides where every allocation goes, and the attribute holds a function,
and everything it calls, to placements off the heap: a value it builds and keeps to itself is in
its region, and is fine. What goes to the heap is what the editor shows as `heap: …` when
hovering an allocation: a value stored where a region cannot follow, a copy assigned to a
field, `Rc`, a static. A container the function was lent grows wherever its caller put it,
which may be the heap, so growing one is refused too; so is a call through a function value
that is not known by name. What C and C++ code allocate inside themselves is not looked into,
and a path that panics does not count.

```dz
#[no_heap]
fn mix(out: &[]f32, history: &mut List<f32>) kills history@items {
    history.push(out[0])
}

on start() {
    let out: [1]f32 = [0.5]
    let mut history = List<f32>()
    mix(&out, &mut history)
}
```

```dz
#[no_heap]
fn mix(out: &[]f32) -> f32 {
    let mut scratch = List<f32>()
    scratch.push(out[0])
    return scratch[0]
}

on start() {
    let out: [1]f32 = [0.5]
    let _ = mix(&out)
}
```

## DZ0441

Each thread that names a `#[thread_local]` static has one of its own (spec §7.7). A reference to it is
to the one of the thread that took it, which may write it by name while another thread reads through
the reference. So no such reference is given to a call in `parallel`, used in a pass of a `parallel
for` or looped over by one, nor to a function that gives it to one (spec §22.3). Copy the value into a local and lend that, or name the static
in the code that runs there, for that thread's own.

```dz
#[thread_local]
static HITS: i32 = 0

fn hit() {
    HITS += 1
}

fn show(n: &i32) {
    println!("{}", n)
}

on start() {
    parallel {
        hit()
        show(&HITS)
    }
}
```

```dz
#[thread_local]
static HITS: i32 = 0

fn hit() {
    HITS += 1
}

fn show(n: &i32) {
    println!("{}", n)
}

on start() {
    let hits = HITS
    parallel {
        hit()
        show(&hits)
    }
}
```

## DZ0442

A default is run by nothing that names it: `let x: T` in a generic function, a literal that
leaves a field out, `resize` on a list and a call that leaves an argument out all run one,
and no signature between them and the reader says so. If one freed what a static holds, a
reference into that static would go on being read. So a field's, a payload's and a
parameter's default kill no static, and nor does a constructor that can be called with no
arguments, which is what `let x: T` runs (spec §6.7, D-0270). Call the function where the
value is built: its `kills` clause is seen there.

```dz
#[thread_local]
static LOG: List<String> = List<String>()

fn next_id() -> i32 kills LOG {
    LOG.clear()
    return 1
}

struct Unit {
    pub id: i32 = next_id()
}

on start() {
    let u = Unit{}
    println!("{}", u.id)
}
```

```dz
#[thread_local]
static LOG: List<String> = List<String>()

fn next_id() -> i32 kills LOG {
    LOG.clear()
    return 1
}

struct Unit {
    pub id: i32
}

on start() {
    let u = Unit{ id: next_id() }
    println!("{}", u.id)
}
```
