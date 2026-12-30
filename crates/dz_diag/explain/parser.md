# The parser, DZ02xx

## DZ0201

The grammar wanted one particular token here — a `)` to close a call, a `{` to open a body,
a `:` before a type — and found something else. The label names what was expected.

```dz
on start() {
    let total = add(1, 2
    println!("{}", total)
}

fn add(a: i32, b: i32) -> i32 {
    return a + b
}
```

```dz
on start() {
    let total = add(1, 2)
    println!("{}", total)
}

fn add(a: i32, b: i32) -> i32 {
    return a + b
}
```

## DZ0202

At the top of a file, and in a type's body, only declarations may appear: `fn`, `struct`,
`enum`, `union`, `trait`, `impl`, `const`, `static`, `import`, a macro. A statement belongs
inside a function.

```dz
let limit = 10

on start() {
    println!("{}", limit)
}
```

```dz
const LIMIT: i32 = 10

on start() {
    println!("{}", LIMIT)
}
```

## DZ0203

An operand was wanted — a literal, a name, a call, a bracketed expression — and the line
ended or an operator came instead.

```dz
on start() {
    let x = (4 * )
    println!("{}", x)
}
```

```dz
on start() {
    let x = 4 * 2
    println!("{}", x)
}
```

## DZ0204

After `:` in a binding or parameter, and after `->`, a type is wanted: a name such as `i32`
or `Player`, or a form built from one — `&T`, `^T`, `[]T`, `[4]T`, `T?`.

```dz
fn half(x: ) -> i32 {
    return x / 2
}

on start() {
    println!("{}", half(4))
}
```

```dz
fn half(x: i32) -> i32 {
    return x / 2
}

on start() {
    println!("{}", half(4))
}
```

## DZ0205

`a < b < c` does not mean "b is between a and c" in Dazzle, and in C++ it means something
nobody wants — `(a < b) < c`, comparing a `bool` with a number. So comparisons do not chain
(spec §11.1): write both comparisons and join them.

```dz
on start() {
    let x = 5
    if 0 < x < 10 {
        println!("in range")
    }
}
```

```dz
on start() {
    let x = 5
    if 0 < x && x < 10 {
        println!("in range")
    }
}
```

## DZ0206

A few words are kept back for features that may come later — `async`, `await`, `where`,
`yield`, `comptime`, `collect` — so they cannot be names today (spec §2.7).

```dz
on start() {
    let yield = 3
}
```

```dz
on start() {
    let produced = 3
    println!("{}", produced)
}
```

## DZ0207

A `let` binds a name, or takes a tuple apart into names: `let x = …`, `let (a, b) = …`. A
literal or an expression cannot be bound to.

```dz
on start() {
    let 5 = 5
}
```

```dz
on start() {
    let five = 5
    println!("{}", five)
}
```

## DZ0208

A macro invocation's brackets are collected before the macro sees them, so one left open
runs to the end of the file. The label is on the bracket left open, which is more use than
where the parser noticed. (An open bracket elsewhere is reported where its partner was
expected, as DZ0201.)

```dz
macro twice -> expr {
    pattern { ( $e: expr ) }
    expand { $e * 2 }
}

on start() {
    let n = twice!(4
```

```dz
macro twice -> expr {
    pattern { ( $e: expr ) }
    expand { $e * 2 }
}

on start() {
    let n = twice!(4)
    println!("{}", n)
}
```

## DZ0209

Assignment is a statement and produces no value (spec §11.1), so `a = b = 0` does not
assign twice, and `if x = 3` is never a typo that compiles. Assign each on a line of its own.

```dz
on start() {
    let mut a = 1
    let mut b = 2
    a = b = 0
    println!("{} {}", a, b)
}
```

```dz
on start() {
    let mut a = 1
    let mut b = 2
    b = 0
    a = b
    println!("{} {}", a, b)
}
```

## DZ0210

In the head of an `if`, `while`, `for` or `switch`, a `{` starts the body, so a struct
literal there would be read as one: `if p == Point{ x: 1 } {` opens the body at the
literal's brace. Put the literal in brackets, `(Point{ x: 1 })`, or bind it first.

No example: the parser reports this case as DZ0201 at present, and this code is reserved for
it.

## DZ0211

`or` says what to do without a value, so in `a or b or c` the first `or` must still be able to
give none: `a` and `b` are both a `T?` (spec §9.4). Here the first has given a value already, and
the last clause could never run. Take one of the two out.

```dz
fn positive(n: i32) -> i32? {
    if n > 0 {
        return n
    }
    return none
}

on start() {
    let n = positive(-1) or 0 or 1
    println!("{}", n)
}
```

```dz
fn positive(n: i32) -> i32? {
    if n > 0 {
        return n
    }
    return none
}

on start() {
    let n = positive(-1) or (positive(2) or 0)
    println!("{}", n)
}
```

## DZ0212

A loop is a statement and produces no value (spec §10.2), so `break` takes none. Assign
the result to a variable declared before the loop, then `break`.

```dz
on start() {
    let mut i = 0
    loop {
        i += 1
        if i == 3 {
            break 3
        }
    }
}
```

```dz
on start() {
    let mut i = 0
    let mut found = 0
    loop {
        i += 1
        if i == 3 {
            found = i
            break
        }
    }
    println!("{}", found)
}
```

## DZ0213

A destructor and a copy are the `Drop` and `Clone` traits, implemented with `impl` (spec
§6.1) — not special members written into the struct, as they once were and as C++ writes
them.

```dz
struct File {
    pub fd: i32

    drop() {
        println!("closing {}", fd)
    }
}

on start() {
    let f = File{ fd: 3 }
    println!("{}", f.fd)
}
```

```dz
struct File {
    pub fd: i32
}

impl Drop for File {
    fn drop(&mut self) {
        println!("closing {}", fd)
    }
}

on start() {
    let f = File{ fd: 3 }
    println!("{}", f.fd)
}
```

## DZ0214

The receiver alone says whether a method changes its value: `fn bump(&mut self)`. A `mut`
in front of `fn` said it twice and could disagree with itself, so it was removed (r15).
`dz fix` removes it.

```dz
struct Counter {
    pub n: i32

    pub mut fn bump(&mut self) {
        n += 1
    }
}

on start() {
    let mut c = Counter{ n: 0 }
    c.bump()
    println!("{}", c.n)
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

## DZ0216

A union's body lists its variants and its methods (spec §7.5). Data belongs on a variant —
each variant is a struct — or in a struct that holds the union.

```dz
union Shape {
    Circle { r: f32 }
    pub scale: f32
}

on start() {
    let s = Shape::Circle{ r: 1.0 }
}
```

```dz
union Shape {
    Circle { r: f32 }
}

struct Scaled {
    pub shape: Shape
    pub scale: f32
}

on start() {
    let s = Scaled{ shape: Shape::Circle{ r: 1.0 }, scale: 2.0 }
    println!("{}", s.scale)
}
```

## DZ0217

A formatting macro reads like the call it stands for, `println!(…)`; the other intrinsics
are written with `#`, `#location`, `#line`, `#profile("name") { … }` (spec §12.7, §12.9). `dz fix` respells
`#println(…)` and its siblings.

```dz
on start() {
    #println("{}", 1)
}
```

```dz
on start() {
    println!("{}", 1)
}
```

## DZ0218

A `kills` clause names memory by a tie path: a parameter or `self`, then fields, `[*]` for
any element and `@name` for a tie (spec §6.7). A clause with nothing after `kills`, or a
path that breaks off at `.`, `@` or `[`, names nothing.

```dz
fn fill(xs: &mut List<i32>) kills {
    xs.push(1)
}

on start() {
    let mut xs = List<i32>()
    fill(&mut xs)
}
```

```dz
fn fill(xs: &mut List<i32>) kills xs {
    xs.push(1)
}

on start() {
    let mut xs = List<i32>()
    fill(&mut xs)
    println!("{}", xs.len())
}
```

## DZ0219

A struct declares its ties itself, among its members, and says what memory of its own each
stands for: `tie @items = m_data` (spec §6.7). Until r84 a field declared one, `m_data:
own ^mut T in @items`, which could only name the whole field; the struct's own declaration
can also name a field's tie, `tie @items = m_list@items`, or several places at once.

```dz
pub struct Party {
    m_members: List<String> in @members = List<String>()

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

## DZ0220

A `sends` clause says what a function hands from one input to another, so its callers can
place the memory where it will end up (D-0097). Each pair names what is sent, then `to`,
then where it goes: `sends from[*] to store`. A pair with no `to` says what leaves but not
where it goes.

```dz
fn move_last(xs: &mut List<String>, out: &mut List<String>) kills xs@items, xs[*], out@items sends xs[*] out {
    let v = xs.pop() or return
    out.push(v)
}

on start() {
    let mut a = List<String>()
    let mut b = List<String>()
    a.push(String::from("one"))
    move_last(&mut a, &mut b)
}
```

```dz
fn move_last(xs: &mut List<String>, out: &mut List<String>) kills xs@items, xs[*], out@items sends xs[*] to out {
    let v = xs.pop() or return
    out.push(v)
}

on start() {
    let mut a = List<String>()
    let mut b = List<String>()
    a.push(String::from("one"))
    move_last(&mut a, &mut b)
}
```

## DZ0221

A warning. A struct's drop, what runs when one of its values dies, is an implementation of
`Drop`, written beside the struct (spec §6.1). A method named `drop` in the struct's body
is a method like any other: nothing calls it when the value dies, so whatever it does,
printing, closing a file, giving something back, never happens.

```dz
struct Noisy {
    pub name: String

    fn drop(&mut self) {
        println!("drop {}", name)
    }
}

on start() {
    let n = Noisy{ name: String("n") }
    println!("{}", n.name)
}
```

```dz
struct Noisy {
    pub name: String
}

impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", name)
    }
}

on start() {
    let n = Noisy{ name: String("n") }
    println!("{}", n.name)
}
```

## DZ0222

A bitwise `&`, `|` or `^^` that is a comparison's operand is parenthesised. Dazzle binds
`&` tighter than `==`, so `a & b == c` would be `(a & b) == c`; C, C++ and Rust read the
same text as `a & (b == c)`. Written bare it misleads one reader or the other, so the
parentheses say which is meant (spec 11.1).

```dz
on start() {
    let flags: u32 = 6
    if flags & 2 == 2 {
        println!("set")
    }
}
```

```dz
on start() {
    let flags: u32 = 6
    if (flags & 2) == 2 {
        println!("set")
    }
}
```

## DZ0223

`f@(i32, f32)(…)`, which chooses one of a C++ function's overloads by its parameter types,
is not built yet (spec 15.3). Pass arguments whose types pick one overload, as a call does;
where they cannot, give the overload you mean a name of its own in a C++ wrapper and import
that.

```dz
fn describe(x: i32) -> i32 {
    return x
}

on start() {
    println!("{}", describe@(i32)(7))
}
```

```dz
fn describe(x: i32) -> i32 {
    return x
}

on start() {
    println!("{}", describe(7))
}
```

## DZ0224

An argument passed by name is written `name: value`, as a struct literal writes a field
(spec §7.2): `name = value` was its spelling before. `dz fix` writes the `:`.

```dz
fn rect(x: i32, y: i32, w: i32 = 10) -> i32 {
    return x + y * w
}

on start() {
    println!("{}", rect(1, 2, w = 3))
}
```

```dz
fn rect(x: i32, y: i32, w: i32 = 10) -> i32 {
    return x + y * w
}

on start() {
    println!("{}", rect(1, 2, w: 3))
}
```

## DZ0225

Brackets, blocks, types and prefix operators may nest several hundred deep, which is far past
what is written by hand. Every phase of the compiler walks a program by calling itself, so
without a limit a source nested tens of thousands deep would end the compiler, and the editor's
analysis with it. What is nested past the limit is skipped, and the rest of the file is read as
usual.

No example: a program that shows it is a thousand brackets long.
