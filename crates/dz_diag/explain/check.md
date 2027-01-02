# Type checking, DZ05xx

## DZ0501

A value of one type where another is wanted. Dazzle converts nothing implicitly — not
`i32` to `i64`, not `f32` to `f64`, not a number to `bool` (spec §5.1) — so a conversion is
written with `as`.

```dz
fn total(a: i32) -> i64 {
    return a
}

on start() {
    println!("{}", total(3))
}
```

```dz
fn total(a: i32) -> i64 {
    return a as i64
}

on start() {
    println!("{}", total(3))
}
```

## DZ0502

A literal takes its type from where it is used, and must fit that type (spec §2.5): `300`
cannot be a `u8`, nor `-1` a `u32`.

```dz
on start() {
    let level: u8 = 300
    println!("{}", level)
}
```

```dz
on start() {
    let level: u16 = 300
    println!("{}", level)
}
```

## DZ0503

Only a function — a declared one, or a value of function type — can be called with `(…)`.

```dz
on start() {
    let speed = 4
    let x = speed(2)
}
```

```dz
on start() {
    let speed = 4
    let x = speed * 2
    println!("{}", x)
}
```

## DZ0504

Every parameter without a default needs an argument, and no more arguments than parameters
may be given (spec §7.2).

```dz
fn area(w: f32, h: f32) -> f32 {
    return w * h
}

on start() {
    println!("{}", area(2.0))
}
```

```dz
fn area(w: f32, h: f32 = 1.0) -> f32 {
    return w * h
}

on start() {
    println!("{}", area(2.0))
}
```

## DZ0505

The type has no field, variant or member of that name. The help gives the closest one, and
an editor offers it as a fix.

```dz
struct Player {
    pub health: i32
}

on start() {
    let p = Player{ health: 10 }
    println!("{}", p.helth)
}
```

```dz
struct Player {
    pub health: i32
}

on start() {
    let p = Player{ health: 10 }
    println!("{}", p.health)
}
```

## DZ0506

A field or method without `pub` belongs to its type: only the type's own methods reach it
(spec §4). From outside, use a `pub` method — which is what keeps a type's invariant its
own.

```dz
struct Counter {
    count: u32 = 0

    pub fn get(&self) -> u32 {
        return count
    }
}

on start() {
    let c = Counter{}
    println!("{}", c.count)
}
```

```dz
struct Counter {
    count: u32 = 0

    pub fn get(&self) -> u32 {
        return count
    }
}

on start() {
    let c = Counter{}
    println!("{}", c.get())
}
```

## DZ0507

A `let` binding, a parameter and a `&T` are read-only. Write `let mut` for a binding that
changes, `&mut T` for a reference written through, and call a `&mut self` method on
something mutable.

```dz
on start() {
    let total = 1
    total = 2
    println!("{}", total)
}
```

```dz
on start() {
    let mut total = 1
    total = 2
    println!("{}", total)
}
```

## DZ0508

A condition is a `bool`; nothing else is true or false (spec §10.1). Compare explicitly.

```dz
on start() {
    let lives = 3
    if lives {
        println!("alive")
    }
}
```

```dz
on start() {
    let lives = 3
    if lives > 0 {
        println!("alive")
    }
}
```

## DZ0510

A fallible call — one whose function returns `!->` — can fail, and the failure must go
somewhere in the statement that makes the call (spec §9.7): handled with `or`, propagated
with `or return`, or deliberately dropped with `or ignore`.

```dz
fn save() !-> i32 {
    return 1
}

on start() {
    save()
}
```

```dz
fn save() !-> i32 {
    return 1
}

on start() {
    save() or ignore
}
```

## DZ0511

`as` converts between numbers, between enums and their integers, and among pointers inside
`unsafe`. Between any other two types it calls the `As<T>` the type converted from implements,
and is refused where there is none, as between this struct and a number (spec §10.6). Convert
the part you mean, or write the conversion, `impl As<i32> for Vec2`.

```dz
struct Vec2 {
    pub x: f32
    pub y: f32
}

on start() {
    let v = Vec2{ x: 1.0, y: 2.0 }
    let n = v as i32
}
```

```dz
struct Vec2 {
    pub x: f32
    pub y: f32
}

on start() {
    let v = Vec2{ x: 1.0, y: 2.0 }
    let n = v.x as i32
    println!("{}", n)
}
```

## DZ0512

A struct literal may leave a field out when it has a default: its own `= …`, or its type's
where the literal is written, as `let x: T` would build it, so a number is 0 and a `List` is
empty (spec §6.2, D-0132). A reference and a function value have no default, and nor has a type
whose constructors all take arguments. Give those fields, or give the field a default in the
declaration; a function that may be missing is `(fn())?`, which starts as `none`.

```dz
struct Name {
    pub text: String

    pub Name(text: &str) {
        self.text = String(text)
    }
}

struct Player {
    pub name: Name
    pub hp:   i32
}

on start() {
    let p = Player{ hp: 10 }
    println!("{}", p.hp)
}
```

```dz
struct Name {
    pub text: String

    pub Name(text: &str) {
        self.text = String(text)
    }
}

struct Player {
    pub name: Name
    pub hp:   i32
}

on start() {
    let p = Player{ name: Name("ada") }
    println!("{} {}", p.name.text, p.hp)
}
```

## DZ0513

A `switch` on an enum or union covers every variant, or has a `default` (spec §10.3), so
adding a variant later finds every place that has to handle it. An editor and `dz check
--format=json` carry the missing arms as a fix.

A `switch` on an integer, a `char`, a `&str` or a `bool` may leave values out, and then does
nothing for them. Where its own value is used, `let x = switch n { … }`, it needs a `default`
to have one for those, unless it is on a `bool` and has both.

```dz
enum Dir {
    Up
    Down
    Left
}

on start() {
    let d = Dir::Up
    switch d {
        case Up {
            println!("up")
        }
        case Down {
            println!("down")
        }
    }
}
```

```dz
enum Dir {
    Up
    Down
    Left
}

on start() {
    let d = Dir::Up
    switch d {
        case Up {
            println!("up")
        }
        case Down {
            println!("down")
        }
        case Left {
            println!("left")
        }
    }
}
```

## DZ0514

The operator does not apply to these operands. Arithmetic needs two numbers of one type —
`i32 + i64` is refused, as there is no implicit widening — and on a struct an operator is the
trait that implements it, `Add` for `+` (spec §11.2).

```dz
on start() {
    let a: i32 = 1
    let b: i64 = 2
    println!("{}", a + b)
}
```

```dz
on start() {
    let a: i32 = 1
    let b: i64 = 2
    println!("{}", a as i64 + b)
}
```

## DZ0515

`[i]` indexes an array, a slice, a `List`, or a type that implements `Index`. `[a..b]` cuts
an array, a slice, a `List`, or a type that implements `Slice`. Text has neither: it says its
unit, `s.byte(i)` or `s.char(i)`, `s.cut_bytes(a, b)` or `s.cut_chars(a, b)` (spec §5.3).

```dz
on start() {
    let n = 5
    println!("{}", n[0])
}
```

```dz
on start() {
    let ns = [5, 6]
    println!("{}", ns[0])
}
```

## DZ0516

`or return` hands a failure to the caller, so the function must be able to give one back:
its signature needs `!->` (spec §9.5).

```dz
fn load() !-> i32 {
    return 1
}

fn start() -> i32 {
    let n = load() or return
    return n
}

on start() {
    println!("{}", start())
}
```

```dz
fn load() !-> i32 {
    return 1
}

fn start() !-> i32 {
    let n = load() or return
    return n
}

on start() {
    println!("{}", start() or 0)
}
```

## DZ0517

A struct cannot hold a `&T` (spec §5.2, D-0003): a reference is a borrow for the length of a
call, and a field would outlive it. Hold the value, a handle such as `Rc<T>`, or — where the
lifetime is managed by hand — a `^T`.

```dz
struct Camera {
    target: &i32
}

on start() {}
```

```dz
struct Camera {
    target: ^i32
}

on start() {}
```

## DZ0518

`p^` reads what a pointer points at; it applies to a `^T` only. A value is already itself,
and a `&T` is read through without `^`.

```dz
on start() {
    let n = 5
    println!("{}", n^)
}
```

```dz
on start() {
    let n = 5
    let p: ^i32 = &n
    unsafe {
        println!("{}", p^)
    }
}
```

## DZ0519

A struct declares each field once, and a literal sets each field once.

```dz
struct Size {
    pub w: i32
    pub w: i32
}

on start() {}
```

```dz
struct Size {
    pub w: i32
    pub h: i32
}

on start() {}
```

## DZ0520

Neither the type nor any trait it implements has a method of that name. The help names the
closest, or the trait that has it if that trait is implemented for another type.

```dz
struct Counter {
    pub n: i32

    pub fn bump(&mut self) {
        n += 1
    }
}

on start() {
    let mut c = Counter{ n: 0 }
    c.increment()
}
```

```dz
struct Counter {
    pub n: i32

    pub fn bump(&mut self) {
        n += 1
    }
}

on start() {
    let mut c = Counter{ n: 0 }
    c.bump()
    println!("{}", c.n)
}
```

## DZ0521

`none` is the absent value of some `T?`, and `error(…)` the failure of some `!->`
function; on its own neither says which type it is (spec §9.1). Give the binding a type.

```dz
on start() {
    let target = none
}
```

```dz
on start() {
    let target: i32? = none
    println!("{}", target or 0)
}
```

## DZ0522

A `^T` may be null and a `&T` may not, so a pointer becomes a reference only through a check
(spec §5.2): `p or return`, `p or { … }`, or `if let &v = p`.

```dz
fn show(n: &i32) {
    println!("{}", n)
}

on start() {
    let n = 3
    let p: ^i32 = &n
    show(p)
}
```

```dz
fn show(n: &i32) {
    println!("{}", n)
}

on start() {
    let n = 3
    let p: ^i32 = &n
    if let &v = p {
        show(&v)
    }
}
```

## DZ0523

An `or` clause stands in for the value when it is missing, so it must produce a value of the
same type — or leave, with `return`, `break`, `continue` or a panic (spec §9.4).

```dz
fn find() -> i32? {
    return none
}

on start() {
    let n = find() or "nothing"
    println!("{}", n)
}
```

```dz
fn find() -> i32? {
    return none
}

on start() {
    let n = find() or 0
    println!("{}", n)
}
```

## DZ0524

`or ignore` drops a failure and produces nothing, so there is no value to bind. Give a
fallback instead, `or 0`, or call it as a statement of its own.

```dz
fn load() !-> i32 {
    return 1
}

on start() {
    let n = load() or ignore
}
```

```dz
fn load() !-> i32 {
    return 1
}

on start() {
    let n = load() or 0
    println!("{}", n)
}
```

## DZ0525

`or` handles a value that may be missing — a `T?`, a `^T`, a handle — or a call that may
fail. A plain value is always there.

```dz
on start() {
    let n = 4
    println!("{}", n or 0)
}
```

```dz
on start() {
    let n: i32? = 4
    println!("{}", n or 0)
}
```

## DZ0526

A format string is checked where it is written (spec §12.9): it must be a literal, with one
`{}` per argument, specs that suit their arguments, and balanced braces — write `{{` and
`}}` for a literal brace.

```dz
on start() {
    println!("{} and {}", 1)
}
```

```dz
on start() {
    println!("{} and {}", 1, 2)
}
```

## DZ0527

A formatting macro writes any value whose type implements `Format` — numbers, `bool`,
`char`, `str`, `String`, and types of your own that implement it (spec §12.9).

```dz
struct Point {
    pub x: i32
}

on start() {
    let p = Point{ x: 1 }
    println!("{}", p)
}
```

```dz
struct Point {
    pub x: i32
}

impl Format for Point {
    fn format(&self, f: &mut Formatter) {
        f.write_str("Point(")
        x.format(f)
        f.write_str(")")
    }
}

on start() {
    let p = Point{ x: 1 }
    println!("{}", p)
}
```

## DZ0528

Reading or writing through a `^T`, indexing one, casting between pointers, the placement
primitives and calling an `unsafe fn` are raw-memory operations: nothing checks that the
memory is still there, so they go inside `unsafe { … }` (spec §5.2). Forming, copying,
storing and comparing a pointer are all safe.

A C or C++ function that takes a pointer, a reference or a receiver is one too, until its
recipe in `dazzle.toml` vouches for the library with `keeps = […]`, naming the functions
that keep a pointer past the call (`keeps = []` when none do). The ones it names stay
`unsafe` to call; a function taking only values never is (spec §15.2).

So is a call through an `unsafe fn(…)`, the type of a function pointer C gave: what a loader
returns, a callback read from a C struct, a function a header holds in a variable. Nothing says
that the function is of the type the header gives the pointer. Vouch for each call, or once,
by giving the function its type: `unsafe { f as ^void as fn(i32) -> i32 }` (spec §5.4).

```dz
on start() {
    let n = 3
    let p: ^i32 = &n
    println!("{}", p^)
}
```

```dz
on start() {
    let n = 3
    let p: ^i32 = &n
    unsafe {
        println!("{}", p^)
    }
}
```

## DZ0529

`if let` takes a `T?`, a `^T` or a handle. A fallible call's failure carries an `Error`,
which an `if let`'s `else` would silently drop; handle it with `or` (spec §9.4, §9.5).

```dz
fn load() !-> i32 {
    return 1
}

on start() {
    if let n = load() {
        println!("{}", n)
    }
}
```

```dz
fn load() !-> i32 {
    return 1
}

on start() {
    let n = load() or { e ->
        println!("failed: {}", e.message)
        return
    }
    println!("{}", n)
}
```

## DZ0562

A tie path names memory by starting at one of the function's parameters, or `self` in a
method, and going through fields, `[*]` for any element and `@name` for a tie the type
declares (spec §6.7). Each step has to exist: a misspelt parameter or field names nothing.

```dz
pub struct Party {
    pub members: List<String>
}

fn recruit(party: &mut Party) kills party.member {
    party.members.push(String("Ann"))
}

on start() {
    let mut p = Party{ members: List<String>() }
    recruit(&mut p)
}
```

```dz
pub struct Party {
    pub members: List<String>
}

fn recruit(party: &mut Party) kills party.members@items {
    party.members.push(String("Ann"))
}

on start() {
    let mut p = Party{ members: List<String>() }
    recruit(&mut p)
    println!("{}", p.members.len())
}
```

## DZ0563

A `kills` clause is part of the signature, so everyone who may call the function reads it,
and it can only name what they can see (spec §6.7). A `pub` method that names a private
field would tell its callers about something they cannot name themselves. Have the struct
declare a tie for the field instead: the tie is a public name for that private memory.

```dz
pub struct Party {
    m_members: List<String> = List<String>()

    pub fn recruit(&mut self, name: &str) kills self.m_members {
        m_members.push(String(name))
    }
}

on start() {
    let mut p = Party{}
    p.recruit("Ann")
}
```

```dz
pub struct Party {
    m_members: List<String> = List<String>()
    tie @members = m_members@items

    pub fn recruit(&mut self, name: &str) kills self@members {
        m_members.push(String(name))
    }
}

on start() {
    let mut p = Party{}
    p.recruit("Ann")
}
```

## DZ0564

A function can only kill memory its caller lent it to change: through a `&mut` or `^mut`
parameter, or `&mut self` (spec §6.7). Through a `&` it cannot change anything, and what it
takes by value is its own, so nothing the caller holds can point into it.

```dz
pub struct Party {
    pub members: List<String>
}

fn count(party: &Party) -> usize kills party.members {
    return party.members.len()
}

on start() {
    let p = Party{ members: List<String>() }
    println!("{}", count(&p))
}
```

```dz
pub struct Party {
    pub members: List<String>
}

fn count(party: &Party) -> usize {
    return party.members.len()
}

on start() {
    let p = Party{ members: List<String>() }
    println!("{}", count(&p))
}
```

## DZ0565

`in` says where a reference points: into a parameter, or into `self` (spec §6.7). A
number, a `bool` or a value returned whole points into nothing, so there is nothing to say,
and a parameter cannot point into itself.

```dz
pub struct Party {
    pub members: List<String>
}

fn count(party: &Party) -> usize in party {
    return party.members.len()
}

on start() {
    let p = Party{ members: List<String>() }
    println!("{}", count(&p))
}
```

```dz
pub struct Party {
    pub members: List<String>
}

fn leader(party: &Party) -> (&String)? in party.members@items {
    return party.members.first()
}

on start() {
    let p = Party{ members: List<String>() }
    println!("{}", leader(&p) == none)
}
```

## DZ0567

A struct declares each of its ties once, listing everything the tie stands for (spec
§6.7). A second `tie @members` would leave it unclear whether the tie means the first
list, the second, or both; one declaration with both says they live and die together.

```dz
pub struct Party {
    m_members: List<String> = List<String>()
    m_guests: List<String> = List<String>()
    tie @members = m_members@items
    tie @members = m_guests

    pub fn recruit(&mut self, name: &str) kills self@members {
        m_members.push(String(name))
    }
}

on start() {
    let mut p = Party{}
    p.recruit("Ann")
}
```

```dz
pub struct Party {
    m_members: List<String> = List<String>()
    m_guests: List<String> = List<String>()
    tie @members = m_members@items, m_guests@items

    pub fn recruit(&mut self, name: &str) kills self@members {
        m_members.push(String(name))
    }
}

on start() {
    let mut p = Party{}
    p.recruit("Ann")
}
```

## DZ0568

A function type's `kills` clause is the most a function stored in it may kill, and a call
through a value of the type kills only that (spec §6.7). A function that kills more does not
fit: a call through the value would end references the caller was told survive. A function
type with no clause promises to kill nothing.

A function that kills a `static` is not given to C either (spec §15.2): C may run it in any later
call, and a call into C says nothing of it. Have it set a flag, or add to an array of a fixed
length, and do the rest when C has returned.

```dz
pub struct Party {
    pub members: List<String>
}

fn recruit(p: &mut Party) kills p.members@items {
    p.members.push(String("Ann"))
}

fn twice(f: fn(p: &mut Party), p: &mut Party) {
    f(p)
    f(p)
}

on start() {
    let mut p = Party{ members: List<String>() }
    twice(recruit, &mut p)
}
```

```dz
pub struct Party {
    pub members: List<String>
}

fn recruit(p: &mut Party) kills p.members@items {
    p.members.push(String("Ann"))
}

fn twice(f: fn(p: &mut Party) kills p.members@items, p: &mut Party) kills p.members@items {
    f(p)
    f(p)
}

on start() {
    let mut p = Party{ members: List<String>() }
    twice(recruit, &mut p)
    println!("{}", p.members.len())
}
```

## DZ0569

`const` before a type says its memory is static, so nothing ever kills it (spec §5.3). Only
text has that so far: `const str`, a literal's or a constant's text. A number is copied
wherever it goes and needs no such promise, and static tables (`const []T`) wait for a
program that needs them.

```dz
fn scale(x: const i32) -> i32 {
    return x * 2
}

on start() {
    println!("{}", scale(3))
}
```

```dz
fn label(big: bool) -> const &str {
    if big {
        return "large"
    }
    return "small"
}

on start() {
    println!("{}", label(true))
}
```

## DZ0570

Every reference a function returns says where it points, so a caller knows which of its own
calls can end it (spec §6.7). With one view input — a reference, a pointer, a slice or a
`str` — a result that holds a view is in that input, and nothing needs writing. With more
than one, the signature must say which with `in`, or name several in parentheses when the
result may be in any of them. The same goes for a struct, tuple or optional holding a view,
such as an iterator. The fix offered names every input; narrow it to what the body returns.

```dz
fn longer(a: &str, b: &str) -> &str {
    if a.byte_len >= b.byte_len {
        return a
    }
    return b
}

on start() {
    println!("{}", longer("ab", "c"))
}
```

```dz
fn longer(a: &str, b: &str) -> &str in (a, b) {
    if a.byte_len >= b.byte_len {
        return a
    }
    return b
}

on start() {
    println!("{}", longer("ab", "c"))
}
```

## DZ0571

A function that returns a reference, a slice or a `str`, or something holding one, with no
view among its inputs, returns a view of something its caller cannot see die (spec §6.7):
its own local, which is gone, or memory no signature names. Text that never dies is a
`const str`, and anything else is returned owned, or the memory it points into is passed in.
A raw pointer or a `cstr` from nothing stays untied, since it may own what it points at.

```dz
fn greeting(formal: bool) -> &str {
    if formal {
        return "good day"
    }
    return "hi"
}

on start() {
    println!("{}", greeting(true))
}
```

```dz
fn greeting(formal: bool) -> const &str {
    if formal {
        return "good day"
    }
    return "hi"
}

on start() {
    println!("{}", greeting(true))
}
```

## DZ0572

A function type's `in` is everything the result of a function stored in it may point into,
and a call through a value of the type ends that result only when one of those dies (spec
§6.7). A function whose result may point into more does not fit: a caller could keep the
result past the death of memory the type never named. With no `in`, a function type's
result is in its one view input, as a declaration's is.

```dz
fn longer(a: &str, b: &str) -> &str in (a, b) {
    if a.byte_len >= b.byte_len {
        return a
    }
    return b
}

fn first(a: &str, b: &str) -> &str in a {
    return a
}

fn show(f: fn(a: &str, b: &str) -> &str in a) {
    println!("{}", f("ab", "c"))
}

on start() {
    show(first)
    show(longer)
}
```

```dz
fn longer(a: &str, b: &str) -> &str in (a, b) {
    if a.byte_len >= b.byte_len {
        return a
    }
    return b
}

fn first(a: &str, b: &str) -> &str in a {
    return a
}

fn show(f: fn(a: &str, b: &str) -> &str in (a, b)) {
    println!("{}", f("ab", "c"))
}

on start() {
    show(first)
    show(longer)
}
```

## DZ0573

A trait method's `kills` clause is the most any implementation may kill, and its `in` the
most an implementation's result may point into (spec §6.7). A call through the trait — in
generic code, or on a trait object — reads only the trait's, so an implementation that
kills more, or returns a view of something the trait does not name, would end or keep
references that nobody was told about. An implementation may promise less: `kills
self@items` under a trait's `kills self` is fine.

```dz
pub struct Bag {
    pub items: List<i32>
}

trait Fill {
    fn fill(&mut self)
}

impl Fill for Bag {
    fn fill(&mut self) kills self.items@items {
        items.push(1)
    }
}

on start() {
    let mut b = Bag{ items: List<i32>() }
    b.fill()
    println!("{}", b.items.len())
}
```

```dz
pub struct Bag {
    pub items: List<i32>
}

trait Fill {
    fn fill(&mut self) kills self
}

impl Fill for Bag {
    fn fill(&mut self) kills self.items@items {
        items.push(1)
    }
}

on start() {
    let mut b = Bag{ items: List<i32>() }
    b.fill()
    println!("{}", b.items.len())
}
```

## DZ0574

A view struct may hold a reference, but a reference has no zero value, so a value of the
struct has no defaults to start from (spec 6.2, 6.7). A literal names every reference
field, and a constructor binds each one in its opening statements, before any other: `m_map
= map` there makes the field refer to `map`, where any later assignment writes through it.
So a reference field takes no default, a binding of such a struct needs a value, and the
field may not refer into the struct itself, which a copy or a move would leave behind.

```dz
pub struct Bag {
    pub n: i32 = 3
}

view struct Peek {
    m_count: i32 = 0
    m_bag: &Bag
    tie @bag = m_bag

    pub Peek(bag: &Bag into @bag) {
        m_count = 1
        m_bag = bag
    }

    pub fn n(&self) -> i32 {
        return m_bag.n + m_count
    }
}

on start() {
    let b = Bag{}
    let p = Peek(&b)
    println!("{}", p.n())
}
```

```dz
pub struct Bag {
    pub n: i32 = 3
}

view struct Peek {
    m_count: i32 = 0
    m_bag: &Bag
    tie @bag = m_bag

    pub Peek(bag: &Bag into @bag) {
        m_bag = bag
        m_count = 1
    }

    pub fn n(&self) -> i32 {
        return m_bag.n + m_count
    }
}

on start() {
    let b = Bag{}
    let p = Peek(&b)
    println!("{}", p.n())
}
```

## DZ0575

Text is borrowed from what owns it, a `String` or a literal's static memory, so it is
written as a reference (spec 5.3, D-0093): `&str`, never a bare `str`. Static text is
`const &str`, since the constness is the reference's. Text that may be absent is `(&str)?`,
a reference or nothing whose empty case is `none`, where it was `str?` and then `^str`.
There is no `&mut str`:
text is changed through the `String` that owns it. `dz fix` respells each of these.

```dz
fn greet(name: str) -> (&str)? in name {
    if name.byte_len == 0 {
        return none
    }
    return name
}

on start() {
    let n = greet("ada") or return
    println!("{}", n)
}
```

```dz
fn greet(name: &str) -> (&str)? in name {
    if name.byte_len == 0 {
        return none
    }
    return name
}

on start() {
    let n = greet("ada") or return
    println!("{}", n)
}
```

## DZ0577

A slice is a view of elements something else owns, so it is borrowed as text is and written
as a reference (spec 5.3, D-0093): `&[]T`, and `&mut []T` when its elements may be written,
never a bare `[]T` or `[]mut T`. The writability is the reference's, so `&[]mut T` is
written `&mut []T`. A table in static storage is `const &[]T`, and a slice that may be
absent is `(&[]T)?`, empty as `none`, where it was `^[]T`. `dz fix` respells each of these.

```dz
fn total(xs: []i32) -> i32 {
    let mut t = 0
    for x in xs {
        t += x
    }
    return t
}

on start() {
    let a = [1, 2, 3]
    println!("{}", total(a[..]))
}
```

```dz
fn total(xs: &[]i32) -> i32 {
    let mut t = 0
    for x in xs {
        t += x
    }
    return t
}

on start() {
    let a = [1, 2, 3]
    println!("{}", total(a[..]))
}
```

## DZ0578

A C string is borrowed as text is (spec 5.3, 15.2, D-0093): `&cstr` views what owns it,
a `String` say, and is tied to it, so it cannot outlive the `String`'s growth. A literal's is
`const &cstr`, which never dies, and C's own pointer is `^cstr`, untied and possibly null:
what a C function returns, and what a C `const char*` parameter takes. A bare `cstr`, `const
cstr`, `&mut cstr` and `^mut cstr` are respelled by `dz fix`.

```dz
fn shout(s: &String) -> cstr in s@text {
    return s.as_cstr()
}

on start() {
    let s = String("hey")
    println!("{}", shout(&s))
}
```

```dz
fn shout(s: &String) -> &cstr in s@text {
    return s.as_cstr()
}

on start() {
    let s = String("hey")
    println!("{}", shout(&s))
}
```

## DZ0579

`#placement` is where the value a function makes is placed: a constructor's own value, or
the result of a function returning something that owns memory (spec 14.6). A `std`
container reads it, in `unsafe`, to take memory from there. A parameter's default is filled
in by each caller instead, so `#placement` there would be the caller's placement, handed to
whatever the function builds, which is the allocator parameter D-0091 took out of the
language.

No example: `#placement` is the standard library's (DZ0917), so only `std` can write it.

## DZ0580

An integer `/` or `%` whose divisor is a constant zero. An integer division by zero panics
when it runs (spec 5.1), so a divisor the compiler can see is always zero would panic every
time: it is reported here instead. A constant counts, as does an expression of constants
that comes to zero. A float division by zero is not an error: IEEE 754 gives an infinity or
NaN.

```dz
const BUCKETS: i32 = 0

fn bucket(hash: i32) -> i32 {
    return hash % BUCKETS
}

on start() {
    println!("{}", bucket(7))
}
```

```dz
const BUCKETS: i32 = 16

fn bucket(hash: i32) -> i32 {
    return hash % BUCKETS
}

on start() {
    println!("{}", bucket(7))
}
```

## DZ0581

Every value that owns memory has a home, the region or heap the compiler placed it in, and
`x@home` names it (D-0097). No struct declares it: a value's home follows from where it was
placed, and its parts live where it lives. So `@home` is reserved, as a keyword is, and a
struct's own tie takes another name.

```dz
pub struct House {
    m_rooms: List<String> = List<String>()
    tie @home = m_rooms@items

    pub fn rooms(&self) -> usize {
        return m_rooms.len()
    }
}

on start() {
    let h = House{}
    println!("{}", h.rooms())
}
```

```dz
pub struct House {
    m_rooms: List<String> = List<String>()
    tie @rooms = m_rooms@items

    pub fn rooms(&self) -> usize {
        return m_rooms.len()
    }
}

on start() {
    let h = House{}
    println!("{}", h.rooms())
}
```

## DZ0582

`@home` names where a value's memory is, the region or heap it was placed in (D-0097). It
has one use in a signature: after a result's `in`, saying that an owned result taken out of
an input lives in that input's home, `-> String in xs@home`. It ends its path, since a home
has nothing inside to name. A home is never killed, a view says where it points rather than
where memory lives, a `sends` names values, which carry their homes with them, and a value
that owns no memory has no home.

```dz
fn last_of(xs: &mut List<String>) kills xs@home {
    xs.clear()
}

on start() {
    let mut a = List<String>()
    a.push(String::from("one"))
    last_of(&mut a)
}
```

```dz
fn last_of(xs: &mut List<String>) -> String in xs@home kills xs@items, xs[*] {
    return xs.pop() or String()
}

on start() {
    let mut a = List<String>()
    a.push(String::from("one"))
    println!("{}", last_of(&mut a))
}
```

## DZ0583

A `sends` clause says a function hands what one input owns to another (D-0097). What is sent
must be the function's to give: a parameter taken by value, or something reached through a
`&mut` parameter, `&mut self` or a static. Where it goes must be something the function can
change: a `&mut` parameter, `&mut self` or a static. A `&` parameter can be neither, since
the function may not take from it or add to it.

```dz
fn keep(v: String, out: &List<String>) sends v to out {
    println!("{} {}", v, out.len())
}

on start() {
    let names = List<String>()
    keep(String::from("one"), &names)
}
```

```dz
fn keep(v: String, out: &mut List<String>) kills out@items sends v to out {
    out.push(v)
}

on start() {
    let mut names = List<String>()
    keep(String::from("one"), &mut names)
}
```

## DZ0584

A function type's `sends` clause is the most a function stored in it may hand from one input
to another (D-0097), and a call through a value of the type places its arguments by it: a
value it is told stays in the call may be built in the caller's region. A function that sends
more does not fit, since it could keep that value in a container that outlives the region. A
function type with no `sends` promises to send nothing.

```dz
fn stash(xs: &mut List<String>, s: String) kills xs@items sends s to xs {
    xs.push(s)
}

fn put(f: fn(xs: &mut List<String>, s: String) kills xs@items, xs: &mut List<String>) kills xs@items {
    f(xs, String::from("kept"))
}

on start() {
    let mut names = List<String>()
    put(stash, &mut names)
}
```

```dz
fn stash(xs: &mut List<String>, s: String) kills xs@items sends s to xs {
    xs.push(s)
}

fn put(f: fn(xs: &mut List<String>, s: String) kills xs@items sends s to xs, xs: &mut List<String>) kills xs@items {
    f(xs, String::from("kept"))
}

on start() {
    let mut names = List<String>()
    put(stash, &mut names)
    println!("{}", names.len())
}
```

## DZ0585

A field and a method of one type may not share a name (spec §7.3). Inside a method a field is
in scope unqualified, so a bare `shape` would name the field and the method alike; and the
C++ a type becomes has one name for one member. Rename one of them: a getter is usually
`get_shape()`, or the field `m_shape`.

```dz
struct Holder {
    pub shape: i32 = 1

    pub fn shape(&self) -> i32 {
        return shape
    }
}

on start() {
    let h = Holder{}
    println!("{}", h.shape())
}
```

```dz
struct Holder {
    m_shape: i32 = 1

    pub fn shape(&self) -> i32 {
        return m_shape
    }
}

on start() {
    let h = Holder{}
    println!("{}", h.shape())
}
```

## DZ0586

Text says its unit when it is measured (spec §5.3). In UTF-8 a character takes one to four
bytes, so a length in bytes and a length in characters differ for any text outside ASCII,
and `s.len` did not say which it was. `s.byte_len` is the length in bytes, which is what
`s.len` was and what `find` and `split` count in; `s.len()` counts the characters, reading
the text to do it. `dz fix` writes `byte_len`, which keeps what the program meant.

```dz
on start() {
    let s = "café"
    println!("{}", s.len)
}
```

```dz
on start() {
    let s = "café"
    println!("{} bytes, {} characters", s.byte_len, s.len())
}
```

## DZ0587

Every container keeps the allocator it was placed in, so the size of that handle is paid
by every `String` and `List`, and by every function returning one, which takes where its
result goes. A trait object of any other trait is two words, the object's address and the
table of its implementation's functions. A `^mut Allocator` is one: each allocator keeps that
table as its hidden first field, as a C++ class with `virtual` functions does, and the
handle is the allocator's address alone (D-0103).

Only a struct of the module's own can have that field there. An enum or a primitive has no
fields, a generic struct would need a table for each instance, and a struct with a base or a
`virtual` method starts with something else. Keep what the allocator needs in a struct, as a
field of it if it must be one of those.

No example: `Allocator` is the standard library's own (T-0159), so only `std` implements it.

## DZ0588

A `Box` is one word, the address of its value, as C++'s `unique_ptr` is. The allocator the
value came from is kept in the allocation just before it, and when the box is dropped, the
size of what it frees and the drop it runs are those of the type the value was made as. For
a `Box<UiElement>` holding a `Button`, the box finds them through `UiElement`'s vtable, the
table every struct with a `virtual` method has (D-0104).

A struct with no `virtual` method has no vtable, so a `Box` of it can only drop and free
exactly that struct, and a derived value in it would lose its own fields' drops and be freed
at the wrong size. C++ has the same rule, unenforced: a `unique_ptr<Base>` deleting a derived
object through a base with no virtual destructor is undefined. Give the base a `virtual`
method, keep the box at the derived type, or share the value with an `Rc`, whose allocation
records the type it was made as and which converts to any base.

```dz
struct Shape {
    pub x: f32 = 0.0
}

struct Circle : Shape {
    pub radius: f32 = 1.0
}

on start() {
    let s: Box<Shape> = Box<Circle>(Circle{ radius: 2.0 })
    if let &shape = s {
        println!("{}", shape.x)
    }
}
```

```dz
struct Shape {
    pub x: f32 = 0.0

    pub virtual fn area(&self) -> f32 {
        return 0.0
    }
}

struct Circle : Shape {
    pub radius: f32 = 1.0

    override fn area(&self) -> f32 {
        return 3.14 * radius * radius
    }
}

on start() {
    let s: Box<Shape> = Box<Circle>(Circle{ radius: 2.0 })
    if let &shape = s {
        println!("{}", shape.area())
    }
}
```

## DZ0589

A trait's method may have type parameters of its own, `fn write<T: Format>(&mut self,
value: T)`, and like any generic function it is one function per type argument, and per
implementation: `Log`'s `write<i32>` and `Loud`'s `write<&str>` are made where a call names
them. That needs the receiver's type. A trait object, `^Writer` or `&Writer`, hides it
behind a vtable of one function per method, built once per type, and a method that is many
functions has no slot there (D-0108, spec §7.6, §8.1). Rust has the same rule.

The trait's other methods are still called through the object. Call the generic one on a
value whose type is known, or take a parameter bounded by the trait, which is one function
per type it is called with.

```dz
trait Writer {
    fn write<T: Format>(&mut self, value: T)
}

struct Log {}

impl Writer for Log {
    fn write<T: Format>(&mut self, value: T) {
        println!("{}", value)
    }
}

fn emit(w: &mut Writer) {
    w.write(3)
}

on start() {
    let mut log = Log{}
    emit(&mut log)
}
```

```dz
trait Writer {
    fn write<T: Format>(&mut self, value: T)
}

struct Log {}

impl Writer for Log {
    fn write<T: Format>(&mut self, value: T) {
        println!("{}", value)
    }
}

fn emit<W: Writer>(w: &mut W) {
    w.write(3)
}

on start() {
    let mut log = Log{}
    emit(&mut log)
}
```

## DZ0590

A type with constructors can be built at its default only through one that takes no arguments
and is visible where it is built (spec §6.2), as in C++. So `let x: T` is refused when `T`'s
constructors are private or all take arguments, and so is the same thing reached another way:
an array, a tuple or a field of `T`, a constructor that leaves such a field unassigned, or a
generic body such as `List::resize` instantiated with `T`. Give the value one: call a
constructor or a function of the type, and for a `List`, add each element with `push`.

A function value, `fn()`, is never null (spec §5.4), so it has no default either, and neither has
what holds one. Give it a function, or make it optional, `(fn())?`, which starts as `none`. An enum
starts as its variant that is 0 (spec §7.4), so one with none, `enum Failure { Odd = 1  Even }`, has no
default: give it a value, make it optional, or give the enum a variant that is 0.

A constructor assigns each field whose type has no default, inherited ones included, before it reads
that field or calls a method of `self`.

```dz
struct Ticket {
    pub id: i32 = 0

    Ticket(id: i32) {
        self.id = id
    }

    pub fn issue() -> Ticket {
        return Ticket(1)
    }
}

on start() {
    let t: Ticket
    println!("{}", t.id)
}
```

```dz
struct Ticket {
    pub id: i32 = 0

    Ticket(id: i32) {
        self.id = id
    }

    pub fn issue() -> Ticket {
        return Ticket(1)
    }
}

on start() {
    let t = Ticket::issue()
    println!("{}", t.id)
}
```

## DZ0591

`mut` before a parameter's name lets the body write the parameter, which is the function's
own: `fn drain<view T: Iterate>(mut it: T)` may step `it`, and `mut rest: &str` may cut it
shorter (spec §7.2). A reference is different. It is never pointed at anything else:
assigning to a `&mut T` writes through it, into what it refers to, with or without `mut`,
and a `&T` cannot be written at all. So `mut` on one would change nothing, and is refused
rather than read as a promise it does not keep. What makes a reference writable is its
type, `&mut T`.

```dz
fn reset(mut n: &mut i32) {
    n = 0
}

on start() {
    let mut x = 5
    reset(&mut x)
}
```

```dz
fn reset(n: &mut i32) {
    n = 0
}

on start() {
    let mut x = 5
    reset(&mut x)
}
```

## DZ0592

A static is one place for the whole program, so two threads touching a plain one would race
on it. A function that touches a plain static, or calls a function that does, or calls C its
recipe does not mark `thread_safe`, runs on the main thread only, and says so with
`#[main_thread]` (spec §22.5). That is what keeps it from `spawn` and every other way code
runs on another thread: a `#[main_thread]` function is not a plain `fn(…)`. The mark is
written rather than worked out, as a `kills` clause is, so a change to one body never
silently stops a thread starting somewhere else; `dz fix` writes it. A `const`, a
`#[thread_local]` static, a `Mutex` or an atomic needs no mark, and neither does a static
touched only inside `unsafe`, which vouches for it there. An entry point, `on start`, a `#[test]`
or a `#[bench]`, is on the main thread already.

```dz
static FRAME_COUNT: u64 = 0

fn tick() {
    FRAME_COUNT += 1
}

on start() {
    tick()
}
```

```dz
static FRAME_COUNT: u64 = 0

#[main_thread]
fn tick() {
    FRAME_COUNT += 1
}

on start() {
    tick()
}
```

## DZ0593

`#[main_thread]` keeps a function off every thread but the main one. Written on a function
whose body touches no plain static and calls nothing that does, it would keep the function
from threads for nothing, and keep its callers there too (spec §22.5). So it is written
exactly where it is needed, as a `kills` clause is; `dz fix` removes it. A `virtual` method
and a trait's method may carry it without needing it themselves, since they speak for what
overrides or implements them.

```dz
#[main_thread]
fn double(n: i32) -> i32 {
    return n * 2
}

on start() {
    println!("{}", double(2))
}
```

```dz
fn double(n: i32) -> i32 {
    return n * 2
}

on start() {
    println!("{}", double(2))
}
```

## DZ0594

A function type without `#[main_thread]`, `fn(…)`, may be called on any thread: it is what
`spawn` takes. A function that runs on the main thread only cannot be one, or calling the
value would run it anywhere (spec §22.5). Write the type `#[main_thread] fn(…)`, which any
function fits, and a call through it is then the main thread's; or store a function that
runs anywhere.

```dz
static COUNT: u64 = 0

#[main_thread]
fn bump() {
    COUNT += 1
}

on start() {
    let f: fn() = bump
    f()
}
```

```dz
static COUNT: u64 = 0

#[main_thread]
fn bump() {
    COUNT += 1
}

on start() {
    let f: #[main_thread] fn() = bump
    f()
}
```

## DZ0595

A call through a trait, or through a base's `virtual` method, does not know which
implementation it reaches, so it may run on any thread unless the trait's method says
`#[main_thread]`. An implementation, an override, or a `drop` cannot need the main thread
when the method it implements does not say so (spec §22.5). Keep the work off plain statics,
with a `Mutex` or an atomic, or mark the trait's method.

```dz
static DRAWN: u32 = 0

trait Shape {
    fn draw(&self)
}

struct Square {
}

impl Shape for Square {
    fn draw(&self) {
        DRAWN += 1
    }
}

on start() {
    let s = Square{}
    s.draw()
}
```

```dz
static DRAWN: Atomic<u32> = Atomic<u32>(0)

trait Shape {
    fn draw(&self)
}

struct Square {
}

impl Shape for Square {
    fn draw(&self) {
        DRAWN.add(1)
    }
}

on start() {
    let s = Square{}
    s.draw()
}
```

## DZ0596

A type is `Send` or `Share` exactly when its fields are, and the compiler works that out
(spec §22.2). An implementation would be a promise nothing checks, that the type is safe on
another thread whatever it holds, so only the standard library makes one, for `Mutex`, the
atomics and the containers whose memory it places for each thread. A type holding a raw
pointer is neither: to share a value between threads, hold it in a `Mutex` or an atomic.

```dz
struct Handle {
    pub at: ^mut i32 = null
}

impl Send for Handle {
}

on start() {
}
```

```dz
struct Counter {
    pub hits: Atomic<u32> = Atomic<u32>(0)
}

on start() {
    let c = Counter{}
    c.hits.add(1)
}
```

## DZ0597

Each line of `parallel { … }` is one call to a function or a method, or a `let` that binds
what one returns, and the calls run at the same time (spec §22.3). An assignment, a loop or a
`let` of anything but a call is not a call, and a call whose value no `let` binds would lose
it. Work out what the calls need before the block, and bind a result with `let`: the name is
there after the block.

```dz
fn square(n: i32) -> i32 {
    return n * n
}

on start() {
    parallel {
        square(3)
    }
}
```

```dz
fn square(n: i32) -> i32 {
    return n * n
}

on start() {
    parallel {
        let a = square(3)
        let b = square(4)
    }
    println!("{} {}", a, b)
}
```

## DZ0598

Every call in `parallel { … }` but the first runs on a thread of its own, so none of them may
need the main thread: a function that touches a plain static, calls C its recipe does not
mark `thread_safe`, or is written `#[main_thread]` (spec §22.3, §22.5). `unsafe` vouches for
a static, never for which thread a function runs on. Call it before or after the block, or
reach the static through an atomic.

```dz
static FRAMES: u64 = 0

#[main_thread]
fn tick() {
    FRAMES += 1
}

on start() {
    parallel {
        tick()
    }
}
```

```dz
static FRAMES: Atomic<u64> = Atomic<u64>(0)

fn tick() {
    FRAMES.add(1)
}

on start() {
    parallel {
        tick()
    }
}
```

## DZ0599

An argument of a call in `parallel { … }` is reached from another thread while the call runs
(spec §22.2, §22.3). Lent as `&T`, it may be read on two threads at once, so `T` is `Share`;
lent as `&mut T` or given by value, it is the other thread's for a while, so `T` is `Send`. A
raw pointer may point at anyone's memory, and a `&mut` inside a view is a second way to write
it. An `Rc` or a `Weak` crosses as its value does (§22.4).

```dz
struct Sprite {
    pub pixels: ^mut u8
}

fn draw(_s: &Sprite) {}

on start() {
    let s = Sprite{ pixels: null }
    parallel {
        draw(&s)
    }
}
```

```dz
struct Sprite {
    pub pixels: List<u8>
}

fn draw(_s: &Sprite) {}

on start() {
    let s = Sprite{ pixels: List<u8>() }
    parallel {
        draw(&s)
    }
}
```

## DZ0905

`SourceLocation` is provided by the language, and it builds one itself: a location is a
constant of the program, recorded by `#location` where it is written (spec §12.7), and held
as that constant's address. A literal would make a location of no place in the program, so
one is never written with braces. An `Error` is a struct of `std`'s and is built with one
as any struct is (spec §9.2).

```dz
fn line_of() -> u32 {
    let l = SourceLocation{ line: 3 }
    return l.line
}

on start() {
    let _ = line_of()
}
```

```dz
fn line_of(l: SourceLocation = #location) -> u32 {
    return l.line
}

on start() {
    let _ = line_of()
}
```

## DZ0906

A `while` may always end, whatever its condition, so definite return does not see that
`while true` never does, and a function ending in one needs a `return` after it that cannot
run. `loop` says the loop ends only by `break` or `return` (spec §10.2, D-0102). `dz fix`
rewrites `while true` as `loop`, and keeps a label.

```dz
fn first_over(limit: i32) -> i32 {
    let mut i = 0
    while true {
        i += 1
        if i > limit {
            return i
        }
    }
    return 0
}

on start() {
    println!("{}", first_over(3))
}
```

```dz
fn first_over(limit: i32) -> i32 {
    let mut i = 0
    loop {
        i += 1
        if i > limit {
            return i
        }
    }
}

on start() {
    println!("{}", first_over(3))
}
```

## DZ0907

A `Nullable` type already says that it may hold nothing: that is what lets `== null`, `if
let` and `or` use it as it is. `Box`, `Rc` and `Weak` are `Nullable`, as is any type that
implements the trait, so an optional of one would have two ways to be empty, `null` and
`none`. Write the type without `?`. A generic's optional that holds a handle, such as what
`pop` on a `List<Box<T>>` returns, becomes the handle with `or null` (spec 5.6, D-0127).

A C pointer, `^T`, is the same: it may already be `null`, so `(^T)?` is not a type either. Write
`^T`, or `(&T)?` for a safe reference or nothing (D-0138).

```dz
struct Node {
    pub next: Box<Node>?
}

on start() {}
```

```dz
struct Node {
    pub next: Box<Node> = null
}

on start() {
    let n = Node{}
    println!("{}", n.next == null)
}
```

## DZ0908

Every enum has `std`'s `Enum` with nothing written: `Kind::from_value(n)`, `Kind::from_name(s)`,
`Kind::variants()` and `k.name()` come with the declaration, and codegen writes them from its
variants. A struct or a union is not a set of named numbers, so no `impl` of `Enum` is
accepted, an enum's included. Write such functions in the type's own body instead (spec 7.4,
D-0130).

```dz
struct Grid {
    pub w: i32
}

impl Enum for Grid {
    fn from_value<N: Integer>(_value: N) -> Grid? {
        return Grid{ w: 0 }
    }

    fn from_name(name: &str) -> Grid? {
        return none
    }

    fn variants() -> const &[]Grid {
        panic!("a grid has no variants")
    }

    fn name(&self) -> const &str {
        return "grid"
    }
}

on start() {}
```

```dz
enum Size {
    Small
    Large
}

on start() {
    let s = Size::from_value(1) or Size::Small
    println!("{}", s.name())
}
```

## DZ0909

A call through a reference to a base, `&Base` or `&mut Base`, is compiled against the base's
declaration, clauses and all: whichever override it reaches, the caller relies on the base's
`kills` for what stays alive, on its `in` for where the result points, and on its `sends` and
`in x@home` for where memory goes. So an `override` may kill, send and point into no more
than the method it overrides says, as an implementation may say no more than its trait
(DZ0573). It may promise less: `kills self.books@items` under a base's `kills self` is fine,
and a call on the derived type itself reads the narrower clause (spec 6.7, 7.3). A base whose
overrides need room says so itself, as the second program's `kills self` does. Clauses are
compared as written: where the base names a tie of its own, `self@things`, an override spells
it the same way, not as the field the tie stands for.

```dz
pub struct Shelf {
    pub books: List<i32>
    pub notes: List<i32>

    pub virtual fn file(&mut self) kills self.books@items {}
}

pub struct Bookcase : Shelf {
    pub override fn file(&mut self) kills self.notes@items {
        notes.push(1)
    }
}

on start() {
    let mut b: Bookcase
    b.file()
    println!("{}", b.notes.len())
}
```

```dz
pub struct Shelf {
    pub books: List<i32>
    pub notes: List<i32>

    pub virtual fn file(&mut self) kills self {}
}

pub struct Bookcase : Shelf {
    pub override fn file(&mut self) kills self.notes@items {
        notes.push(1)
    }
}

on start() {
    let mut b: Bookcase
    b.file()
    println!("{}", b.notes.len())
}
```

## DZ0910

A closure's parameters take their types from where it is used: passed where a `view fn(&Enemy,
&Enemy) -> bool` is wanted, `fn(a, b) { … }` has `a` and `b` of type `&Enemy` (spec §7.8).
Where nothing says what they are, bound to a `let` with no type, say, each one is written,
as a function's are.

```dz
on start() {
    let k = 2
    let times = fn(x) { return x * k }
    println!("{}", times(3))
}
```

```dz
on start() {
    let k = 2
    let times = fn(x: i32) -> i32 { return x * k }
    println!("{}", times(3))
}
```

## DZ0911

`ignore` as a statement says that the failure an `or` clause was given is dropped on purpose:
`f() or ignore`, or, in a block, `f() or { ignore; return }` (spec §9.4). Outside an `or`
clause there is no failure for it to drop. A closure is a body of its own, so an `ignore` in
one belongs to no clause around it.

```dz
fn save() !-> void {
    return
}

on start() {
    save() or ignore
    ignore
}
```

```dz
fn save() !-> void {
    return
}

on start() {
    save() or ignore
}
```

## DZ0912

A warning. An `or { … }` clause given an `Error` that leaves by `return`, and neither binds
the error nor says `ignore`, drops the error without saying so (spec §9.5). In a `!->`
function it reads as `or return`, which passes the error on, and does the opposite: it
returns success, and the error is gone. Write `or return` to pass it on, `ignore` in the
block to drop it on purpose, or bind it, `or { e -> … }`, to use it.

```dz
fn load() !-> i32 {
    return error("missing")
}

fn start() !-> void {
    let v = load() or {
        return
    }
    println!("{}", v)
}

on start() {
    start() or ignore
}
```

```dz
fn load() !-> i32 {
    return error("missing")
}

fn start() !-> void {
    let v = load() or return
    println!("{}", v)
}

on start() {
    start() or { e ->
        println!("{}", e.message)
    }
}
```

## DZ0913

A range with no end is written in two places, where its end is known: the head of a `for`,
`for i in 5..`, which counts up until the body leaves by `break` or `return`, and a cut,
`xs[5..]`, which ends at the sequence's length. Held as a value, in a `let`, passed to a
function, through `indexed()` or in a `parallel for`, it has nowhere to keep the missing end,
so it is refused. Give it an end, or write it in the loop's head (spec 10.4).

```dz
on start() {
    let r = (3..)
    for i in r {
        if i > 5 {
            break
        }
        println!("{}", i)
    }
}
```

```dz
on start() {
    for i in 3.. {
        if i > 5 {
            break
        }
        println!("{}", i)
    }
}
```

## DZ0914

A result's `in` names a place's own bytes: `in self.hero` is the `Actor` itself, not what
it owns. `@*` widens that to anywhere in the value, what it owns included, for a result that
may be anywhere: a trait method, which has no body to say more, or a `pub` function that keeps
room to change (spec 6.7). It ends a result's `in`, and nowhere else: a `kills` already names
everything a place owns, a parameter's `in` and a `lends` name a value, a `sends` names values
that take what they own with them, and a `tie` names one place.

```dz
struct Shelf {
    m_books: List<String>

    pub Shelf() {
        m_books = List<String>()
    }

    pub fn empty(&mut self) kills self@* {
        m_books.clear()
    }
}

on start() {
    let mut s = Shelf()
    s.empty()
}
```

```dz
struct Shelf {
    m_books: List<String>

    pub Shelf() {
        m_books = List<String>()
    }

    pub fn empty(&mut self) kills self {
        m_books.clear()
    }
}

on start() {
    let mut s = Shelf()
    s.empty()
}
```

## DZ0915

A view struct names a tie for each thing it views, and its constructor says which tie each
argument fills: `into @text` on the parameter puts what the argument views into the tie
`@text`, and a caller ties the struct to that argument and to nothing else (spec 6.7). The
tie named must be one the struct declares, `tie @text = m_text`.

```dz
view struct Cursor {
    m_text: &str
    tie @text = m_text

    pub Cursor(text: &str into @txt) {
        m_text = text
    }

    pub fn len(&self) -> usize {
        return m_text.byte_len
    }
}

on start() {
    let c = Cursor("abc")
    println!("{}", c.len())
}
```

```dz
view struct Cursor {
    m_text: &str
    tie @text = m_text

    pub Cursor(text: &str into @text) {
        m_text = text
    }

    pub fn len(&self) -> usize {
        return m_text.byte_len
    }
}

on start() {
    let c = Cursor("abc")
    println!("{}", c.len())
}
```

## DZ0916

`into @t` says which of a view struct's ties an argument fills, so it is written where one
is being made: on a constructor's parameter, or on a function's whose result is a view
struct. The parameter must be one a struct can keep: a reference, a slice, a `&str`, or a
view taken by value (spec 6.7). A function that only reads its argument writes nothing.

```dz
fn size(text: &str into @text) -> usize {
    return text.byte_len
}

on start() {
    println!("{}", size("abc"))
}
```

```dz
fn size(text: &str) -> usize {
    return text.byte_len
}

on start() {
    println!("{}", size("abc"))
}
```

## DZ0917

`#placement` is where the compiler put the value a function makes, as the allocator it
came from. The allocators are the standard library's own (spec 14.6): the compiler places a
program's values, its `List`s and `Box`es among them, so a container of a program's own is
built from those. One that wants raw memory takes it from C, importing `malloc` and `free`
from `stdlib.h` with a recipe (spec 15.1).

```dz
struct Pool {
    m_bytes: ^mut u8 = null

    pub Pool() {
        let a = unsafe { #placement }
    }
}

on start() {
    let _p = Pool()
}
```

```dz
struct Pool {
    m_bytes: List<u8>

    pub Pool() {
        m_bytes = List<u8>(4096)
    }
}

on start() {
    let _p = Pool()
}
```

## DZ0918

`#load` and `#load_bytes` read their file when the program is built, before anything in it
runs, so the path is written out as a string literal: a local, a constant or a call is a
value the program has only when it runs. A program that picks among files at run time
loads each with its own `#load`, or opens the one it wants with `File::open` (spec 12.7).

No example: the right program needs a file beside its source to load.

## DZ0919

The file a `#load` or `#load_bytes` names could not be read. Its path is read from the
directory of the source file that names it, not from where `dz` runs, so a project can be
built from anywhere: `#load("../data/map.txt")` in `src/main.dz` is `data/map.txt` beside
`src`. The note says where it was looked for (spec 12.7).

No example: the file it is about is not a Dazzle program.

## DZ0920

`#load` gives a file as a `const &str`, which is UTF-8 text, so a file that is not, an
image or a UTF-16 text, is refused rather than made into text that is not. `#load_bytes`
gives any file as its bytes, a `const &[]u8` (spec 12.7).

No example: the file it is about is not a Dazzle program.

## DZ0921

Defaults are trailing: a call leaves out the parameters that have defaults from the end, so a
parameter with no default cannot come after one that has a default, or the earlier default could
never be used. Give the later parameter a default too, or move it before the first one that has
one. The parameters after a variadic one are passed by name, in any order, and are not held to
this (spec 7.2).

```dz
fn scale(by: i32 = 2, x: i32) -> i32 {
    return x * by
}

on start() {
    println!("{}", scale(2, 3))
}
```

```dz
fn scale(x: i32, by: i32 = 2) -> i32 {
    return x * by
}

on start() {
    println!("{}", scale(3))
}
```

## DZ0922

Two `view fn` values are not compared. A `view fn` may hold a closure, which is its code and
the address of what it captured, so two closures of the same code over different values, or of
different code over the same ones, have no one answer to `==`. Two plain `fn` values compare:
they are equal when they name the same function. Compare those, or what the closures compute
(spec 5.4).

```dz
fn same(a: view fn(i32) -> i32, b: view fn(i32) -> i32) -> bool {
    return a == b
}

on start() {
    println!("{}", same(fn(x) { return x }, fn(x) { return x }))
}
```

```dz
fn id(x: i32) -> i32 {
    return x
}

fn same(a: fn(i32) -> i32, b: fn(i32) -> i32) -> bool {
    return a == b
}

on start() {
    println!("{}", same(id, id))
}
```

## DZ0923

A value is compared with itself, so the answer does not depend on it: `x == x` is always
`true` and `x < x` always `false`. It is a warning, since it is most often another
variable meant on one side. On a float, `x == x` is `false` for a NaN, and `x != x` is how C
asks whether a value is one: Dazzle asks with `x.is_nan()`.

```dz
on start() {
    let total = 0.0 / 0.0
    if total != total {
        println!("not a number")
    }
}
```

```dz
on start() {
    let total = 0.0 / 0.0
    if total.is_nan() {
        println!("not a number")
    }
}
```

## DZ0924

A variant of a `#[flags]` enum is neither zero nor a single bit. A `#[flags]` enum's value is
any combination of its variants, so each one has to be a flag of its own: a variant that is
two bits at once would be in every combination either of them is in. A variant without
`= n` is one more than the one before, as in any enum, so after `= 2` comes 3, which is two
bits: give each flag its own bit.

```dz
#[flags]
enum Window : u32 {
    Resizable = 2
    Hidden
}

on start() {}
```

```dz
#[flags]
enum Window : u32 {
    Resizable = 2
    Hidden = 4
}

on start() {}
```

## DZ0925

A `switch` over a `#[flags]` enum. Its value may be several flags at once, `.{ .Resizable,
.Hidden }`, which no arm names, so whether any arm would run depends on which flags are set.
Test each flag with `has`, or compare the whole value with `==`.

```dz
#[flags]
enum Window : u32 {
    Resizable = 2
    Hidden = 4
}

fn describe(w: Window) {
    switch w {
        case Resizable { println!("resizable") }
        case Hidden { println!("hidden") }
    }
}

on start() {
    describe(.{ .Resizable, .Hidden })
}
```

```dz
#[flags]
enum Window : u32 {
    Resizable = 2
    Hidden = 4
}

fn describe(w: Window) {
    if w.has(.Resizable) {
        println!("resizable")
    }
    if w.has(.Hidden) {
        println!("hidden")
    }
}

on start() {
    describe(.{ .Resizable, .Hidden })
}
```

## DZ0926

A statement that does nothing: its value is worked out and thrown away, and nothing in it
can have an effect. The usual one is a function named and not called, its parentheses
forgotten; another is a comparison meant as an assignment, `score == 10` for `score = 10`.
A statement made only of names, literals, field reads, indexing, operators, casts and
references, with no call in it, is one. Call the function, keep the value with `let`, or
remove the statement.

```dz
fn draw() {
    println!("drawn")
}

on start() {
    draw
}
```

```dz
fn draw() {
    println!("drawn")
}

on start() {
    draw()
}
```

## DZ0927

A warning. `let start = i`, where `i` is a `&mut` to plain data such as a `usize`, makes
another reference to the same place, not a copy of the value (spec §5, D-0035). So after a
write through `i`, `start` reads the new value. A position, count or old value saved
before changing it is nearly always meant as the value as it was: write its type, `let
start: usize = i`, to copy it. If the reference is what you mean, write that type instead,
`let start: &mut usize = i`, and the warning goes.

```dz
fn advance(i: &mut usize) -> usize {
    let start = i
    i += 3
    return i - start
}

on start() {
    let mut i: usize = 0
    println!("{}", advance(&mut i))
}
```

```dz
fn advance(i: &mut usize) -> usize {
    let start: usize = i
    i += 3
    return i - start
}

on start() {
    let mut i: usize = 0
    println!("{}", advance(&mut i))
}
```

## DZ0928

A field is stored in the value that has it, so a struct with a field of its own type would
hold another of itself, and that another, without end: it has no size (spec §7.3). An
optional, an array, a tuple, a union's payload or another struct in between changes nothing,
since each stores what it holds too. Keep the other value elsewhere: `Box<Node>` owns one or
none, `List<Node>` any number. An index into a `List` that holds them all does as well.

```dz
struct Node {
    pub value: i32
    pub next: Node?
}

on start() {
    let last = Node{ value: 1 }
    println!("{}", last.value)
}
```

```dz
struct Node {
    pub value: i32
    pub next: Box<Node>
}

on start() {
    let last = Node{ value: 1 }
    println!("{}", last.value)
}
```

## DZ0929

A constant is worked out from its value wherever it is used, and so is a default a call or a
literal leaves out. One worked out from itself, directly or by way of another, never has a
value (spec §7.1). Give one of them a value of its own.

```dz
const WIDTH: i32 = HEIGHT * 2
const HEIGHT: i32 = WIDTH / 2

on start() {
    println!("{} {}", WIDTH, HEIGHT)
}
```

```dz
const WIDTH: i32 = HEIGHT * 2
const HEIGHT: i32 = 360

on start() {
    println!("{} {}", WIDTH, HEIGHT)
}
```

## DZ0930

A shift takes its count modulo the width of the value it shifts (spec §5.1), so `1 << 40` on an `i32`,
which is what a number with nothing to type it is, is `1 << 8`: 256. It is a warning, since a constant
count that large is most often a value meant to be wider. `(1 << 40) as i64` widens the result, once
the shift is done.

```dz
on start() {
    let big = (1 << 40) as i64
    println!("{}", big)
}
```

```dz
on start() {
    let big = 1i64 << 40
    println!("{}", big)
}
```

## DZ0931

A `defer` runs as its scope ends (spec §10.5): the function is already returning, or the loop already
going on. A `return` there would replace the value being returned, and a `break` or `continue` would
end a loop from code that runs because the loop is being left, so none of them may leave a `defer`. A
failure in one is handled in it, and a loop that is wholly inside it is left as any other.

```dz
fn close(n: i32) !-> void {
    if n < 0 {
        return error("nothing to close")
    }
    println!("closed {}", n)
}

fn work(n: i32) !-> void {
    defer close(n) or return
    println!("working")
}

on start() {
    work(-1) or ignore
}
```

```dz
fn close(n: i32) !-> void {
    if n < 0 {
        return error("nothing to close")
    }
    println!("closed {}", n)
}

fn work(n: i32) !-> void {
    println!("working")
    close(n) or return
}

on start() {
    work(-1) or ignore
}
```

## DZ0932

`#for f in T::fields` writes its block once for each field of a struct (spec §13.6). An enum, a
union, a tuple, a number, a reference and a C union have no fields of the kind it goes over, and
neither has an imported struct whose fields C++ keeps to itself. Where the type is a parameter, or
the `Self` of a trait, what it is is known only where the function or the `impl` gives it, so the
error says which one did.

```dz
enum Color {
    Red
    Green
}

on start() {
    #for f in Color::fields {
        println!("{}", f.name())
    }
}
```

```dz
struct Color {
    pub red: f32
    pub green: f32
}

on start() {
    #for f in Color::fields {
        println!("{}", f.name())
    }
}
```

## DZ0933

The field a `#for` goes over is a name the compiler replaces, not a value (spec §13.6). Three things
are written with it: `x[f]` is that field of `x`, where `x` is of the type the loop goes over;
`f.name()` is its name, a `&str`; and `f::Type` is its type.

```dz
struct Size {
    pub w: i32
    pub h: i32
}

on start() {
    #for f in Size::fields {
        println!("{}", f)
    }
}
```

```dz
struct Size {
    pub w: i32
    pub h: i32
}

on start() {
    let s = Size{ w: 1, h: 2 }
    #for f: Format in Size::fields {
        println!("{} is {}", f.name(), s[f])
    }
}
```

## DZ0934

A `#for` is written out as one block for each field, one after the other, so there is no loop for a
`break` or a `continue` in it to act on (spec §13.6). Skip the rest of a block with an `if`. A
`return` leaves the function as anywhere, a loop inside the block has its own `break`, and a label
reaches a loop around the `#for`.

```dz
struct Size {
    pub w: i32
    pub h: i32
}

on start() {
    #for f in Size::fields {
        if f.name() == "h" {
            continue
        }
        println!("{}", f.name())
    }
}
```

```dz
struct Size {
    pub w: i32
    pub h: i32
}

on start() {
    #for f in Size::fields {
        if f.name() != "h" {
            println!("{}", f.name())
        }
    }
}
```

## DZ0935

`#for f: Show in T::fields` says that every field's type implements `Show`, which is what lets its
block call `x[f].show()` whatever the field is (spec §13.6). The block is checked once against that,
and each field is checked where `T` is known: this is a field that does not have it. Implement the
trait for the field's type, or write the function or the `impl` for that struct by hand.

```dz
trait Show {
    fn show(&self) {
        #for f: Show in Self::fields {
            self[f].show()
        }
    }
}

impl Show for i32 {
    fn show(&self) {
        println!("{}", self)
    }
}

struct Unit {
    pub hp: i32
    pub alive: bool
}

impl Show for Unit {}

on start() {
    Unit{ hp: 3, alive: true }.show()
}
```

```dz
trait Show {
    fn show(&self) {
        #for f: Show in Self::fields {
            self[f].show()
        }
    }
}

impl Show for i32 {
    fn show(&self) {
        println!("{}", self)
    }
}

impl Show for bool {
    fn show(&self) {
        println!("{}", self)
    }
}

struct Unit {
    pub hp: i32
    pub alive: bool
}

impl Show for Unit {}

on start() {
    Unit{ hp: 3, alive: true }.show()
}
```

## DZ0936

A `#for` goes over every field of a type, and its code may name only what code written in its place
could (spec §4, §13.6). A field it cannot name is an error and is not skipped: a field quietly left
out of a saved file is found much later. A trait's default method stands in the `impl` that takes it,
so an `impl` in the struct's own module goes over the private fields too, which is the usual answer;
a function anyone calls sees only what is `pub`.

```dz
struct Account {
    id: i32
    pub name: i32

    pub Account(id: i32) {
        self.id = id
    }
}

fn names<T>(_x: &T) {
    #for f in T::fields {
        println!("{}", f.name())
    }
}

on start() {
    names(&Account(7))
}
```

```dz
trait Names {
    fn names(&self) {
        #for f in Self::fields {
            println!("{}", f.name())
        }
    }
}

struct Account {
    id: i32
    pub name: i32

    pub Account(id: i32) {
        self.id = id
    }
}

impl Names for Account {}

on start() {
    Account(7).names()
}
```

## DZ0937

`#[no_return]` says that a call never comes back, and its caller relies on it: `find(name) or die("no
such file")` has no value to go on with if `die` returns (spec §12.8). So nothing in the body
returns, and every path ends in what never comes back: `panic!`, `Process::exit`, a `loop` with no
`break`, or a call to another `#[no_return]` function.

```dz
#[no_return]
fn die(why: &str) {
    eprintln!("{}", why)
}

on start() {
    die("no such file")
}
```

```dz
#[no_return]
fn die(why: &str) {
    eprintln!("{}", why)
    Process::exit(1)
}

on start() {
    die("no such file")
}
```

## DZ0938

A program has two events, written in its own module (spec §3.1). `on start` makes the state and takes nothing.
`on tick` is lent that state as `&mut`, again and again, and gives back a `Flow`: `.Continue`, or `.Stop` to end
the program. The state may be of any type that holds no reference, since it lives as long as the program. `on tick`
cannot fail, as nobody would have its error: it handles it, and goes on or stops.

Or a program is on the events a library declares, `pub events<T> { init() !-> T  frame(state: &mut T) -> Flow }`, and
has none of its own two: `on win::init() !-> Game { … }` makes the state, and `on win::frame(game: &mut Game) -> Flow { … }`
is lent it. An event the library lends the state to read, `request(state: &T)`, takes `game: &Game`, and may run on many threads at
once: what it changes is in a `Mutex` or an atomic. Each is handled once, in the form the library calls it with, and the ones with no body in the library must be.
Never both ways in one program, nor the events of two libraries: there, call both from an `on start` and an `on tick` of yours.

```dz
struct Game {
    pub score: i32 = 0
}

on start() -> Game {
    return Game{}
}

on tick(game: &Game) {
    println!("{}", game.score)
}
```

```dz
struct Game {
    pub score: i32 = 0
}

on start() -> Game {
    return Game{}
}

on tick(game: &mut Game) -> Flow {
    game.score += 1
    println!("{}", game.score)
    if game.score == 3 {
        return .Stop
    }
    return .Continue
}
```

## DZ0939

A program starts at `on start`, where it started at `fn main` until r538 (spec §3.1). What was in `main` goes in it as it is:
a program with `on start` alone runs once and ends. `dz fix` rewrites it.

```dz
fn main() {
    println!("hello")
}
```

```dz
on start() {
    println!("hello")
}
```

## DZ0940

`dz dev` runs `reload` for each value where that is kept, one after another (spec §17.6). One that ends what an `Rc` shares,
where the value may be itself, would free what it is run from, and the values after it. Do it in `on tick`, or implement
`Reload` for the type that holds the values.

```dz
struct Room {
    pub lamps: List<Lamp> = List<Lamp>()
}

struct Lamp {
    pub room: Weak<Room>
}

impl Reload for Lamp {
    fn reload(&mut self) {
        if let &mut room = self.room {
            room.lamps.clear()
        }
    }
}
```

```dz
struct Room {
    pub lamps: List<Lamp> = List<Lamp>()
}

struct Lamp {
    pub on: bool = false
}

impl Reload for Room {
    fn reload(&mut self) {
        self.lamps.clear()
    }
}
```

## DZ0941

What `on start` gives back is the program's state, which `on tick` is lent (spec §3.1). It is not an exit code, as `main`'s number is in C:
with no `on tick` nothing uses it, and the program ends with 0. `Process::exit(code)` ends it with another.

```dz
on start() -> i32 {
    println!("no such file")
    return 3
}
```

```dz
on start() {
    println!("no such file")
    Process::exit(3)
}
```

## DZ0942

What is known while the program is built has to fit its type (spec §5.1). A sum that does not stops
a debug build when it runs, and wraps in a release one; here the answer is known already, and a wrap
is almost never what was meant. A wider type holds it. Where a wrap is meant, as in a hash,
`wrapping_add`, `wrapping_sub`, `wrapping_mul` and `wrapping_neg` say so.

```dz
const FULL: u8 = 200

on start() {
    let healed = FULL + 100
    println!("{}", healed)
}
```

```dz
const FULL: u8 = 200

on start() {
    let healed = FULL as i32 + 100
    println!("{}", healed)
}
```
