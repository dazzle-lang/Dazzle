# 12. Metaprogramming

This section covers what the compiler does with a program before and while it checks it:
macros (§12.1–§12.6, §12.11), the compiler's own intrinsics (§12.7), attributes (§12.8),
format strings (§12.9) and build-flag conditionals (§12.10).

Dazzle's metaprogramming is the **declarative macro**: a macro declares the syntax it
accepts and the code it expands to.

The reason for this choice over running code at compile time is tooling. A macro declares
its grammar up front, so the editor can parse an invocation, complete inside it, and report
an error at the right place. None of that is possible when a macro is an opaque function
that eats tokens.

The notation reuses what the rest of the language already means:

- a capture is written like a parameter, `$name: kind`;
- repetition and absence are written like the types that mean them, `[]K` and `K?`;
- what runs while expanding is spelled with `#`, which always means "the compiler does
  something here" (§12.8): `#for`, `#if`, `#error`.

See D-0075.

## 12.1 Anatomy

A macro is a declaration, `macro NAME -> KIND { … }`. Its body is a `pattern`, the grammar
of an invocation, and an `expand`, the code an invocation becomes:

```dz
macro max -> expr {
    pattern { ( $a: expr , $b: expr ) }
    expand {
        let a = $a                  // each capture evaluated once
        let b = $b
        if a > b { a } else { b }   // the last expression is the macro's value
    }
}

on start() {
    let v = max!(3, 7)
    println!("{}", v)
}
```

- `macro NAME -> KIND` says where the macro may be invoked: `decl` where a declaration may
  be, `stmt` where a statement may be, or `expr` where an expression may be, which includes
  a statement. A `type` macro is reserved and not yet available (DZ0606).
- An `expr` macro's `expand` is one expression, or `let` statements and then one
  expression, which is its value. The `let`s are the expansion's own locals (§12.4), and
  evaluate what they bind once, before the value: that is how an expansion uses a capture
  twice and evaluates it once (T-0621).
- `pattern { … }` is the grammar of everything after the macro's name in an invocation.
- `expand { … }` is the output: Dazzle source with `$` holes, and `#for`, `#if` and
  `#error` to shape it (§12.3).
- `syntax Name { … }` declares a reusable sub-grammar, written in `PascalCase` like a type.
  It keeps a pattern readable. A capture of one has a field for each capture inside it,
  which is how nested repetition is reached (`$s.fields` below). A rule that begins with itself,
  directly or through another, is an error (DZ0606): repetition is written `[+]literal`.
- A macro is private to its module by default, like any declaration, and `pub macro`
  exports it (§12.5). Two macros of one name in one module are an error (DZ0609).

A larger macro shows every part. `machine` turns a list of states into a struct for each
state, and a union over them whose `step` runs the active state:

```dz
macro machine -> decl {
    syntax Param {                                    // input: &Input
        $name: ident : $type: type
    }

    syntax Field {                                    // t: f32 = 0
        $name: ident : $type: type $( = $default: expr )?
    }

    syntax State {                                    // state Grow(t: f32 = 0) { … }
        state $name: ident $( ( $fields: [,]Field ) )? {
            $body: code
        }
    }

    pattern {                                         // ButtonState(ctx: &Ctx) { … }
        $name: ident ( $params: [,]Param ) {
            $states: []State
        }
    }

    expand {
        #for s in $states {
            struct $s.name {
                #for f in $s.fields {
                    $f.name: $f.type #if $f.default { = $f.default }
                }

                pub(module) fn update(&mut self, $params) -> $name? {
                    $s.body
                    return none
                }
            }
        }

        union $name {
            #for s in $states {
                $s.name
            }

            // One frame: the active state decides whether there is a next one.
            pub fn step(&mut self, $params) kills self {
                let next: $name? = switch self {
                    #for s in $states {
                        case $s.name(&mut st) { st.update(#for p in $params[,] { $p.name }) }
                    }
                }
                let n = next or return
                self = n
            }
        }
    }
}

#machine ButtonState(ctx: &ButtonCtx, input: &Input, btn: &mut Button) {
    state DefaultState {
        if input.mouse_down && input.over {
            return .TransitionState{}
        }
    }

    state TransitionState(t: f32 = 0) {
        t += ctx.delta_time
        btn.scale = lerp(1, 2, t)
        if t >= 1 {
            return .ChangeSprite{}
        }
    }

    state ChangeSprite {
        btn.sprite = Sprite::Selected
        return .DefaultState{}
    }
}
```

## 12.2 Fragment kinds

A capture is `$name: kind`. The kind is one of these, or the name of a `syntax` rule:

| Kind | Matches |
|---|---|
| `ident` | one identifier |
| `literal` | one literal: a number, string, character, `true` or `false` |
| `type` | a type |
| `expr` | an expression |
| `stmt` | one statement |
| `block` | a braced block, `{ … }` |
| `code` | statements, up to the bracket that closes the group they are in: a block's inside |
| `decl` | one declaration |
| `Name` | the `syntax Name` rule |

Each built-in kind is parsed by the language's own parser. So a `type` hole in a macro gets
the same diagnostics, completion and hover as a type written anywhere else. A kind that is
neither built in nor a `syntax` rule of the macro is an error (DZ0606).

## 12.3 Repetition and options

In a pattern, the shape of a capture is written the way a type is:

- `$x: K?` is optional: matched if the invocation has one here.
- `$xs: []K` is zero or more, one after another.
- `$xs: [,]K` is zero or more separated by `,`, with a trailing `,` allowed. Any one
  punctuation token may stand for the comma: `[;]K`, `[|]K`.
- `$( … )?` is an optional group. Every capture inside it is absent when the group is.

A repetition is never also optional: `[]K` already matches none, so `[]K?` is an error.

Every other token in a pattern matches itself, so `(`, `=`, `state` and `{` in `machine`
are literal. A line break in a pattern is layout. Between the parts of an invocation, line
breaks are skipped; inside a captured fragment they are that fragment's own.

**Matching never backtracks.** An optional or repeated element is taken exactly when the
next token can begin it, and once taken it must complete. So a mismatch is reported at the
token that does not fit, and the editor knows at every point of an invocation which part of
the grammar it is in. An invocation that does not fit is an error (DZ0602, §12.6).

In `expand`:

- `$x` emits a capture as it was written. A repeated capture emits all of its elements, with
  the separators between them; an absent one emits nothing.
- **An `expr` capture is one value**, as if written in brackets, so nothing beside it in
  `expand` takes it apart, as in Rust and unlike C's macros. `$a * $a` of `1 + 2` is 9, `-$a`
  of `1 - 5` is 4, `$p.sum()` of `&p` is `(&p).sum()`, and `if $a == $b { … }` may be given a
  struct literal. Each element of a repeated `expr` is one value too. (D-0183)
- An `expr` capture written twice is evaluated twice, as in C's macros and Rust's: `if $a >
  $b { $a } else { $b }` calls `next_id()` twice in `max!(next_id(), 3)`. An `expr` macro
  binds one it uses twice, `let a = $a`, as §12.1's `max!` does.
- `$x.field` is a capture inside a `syntax` capture. Inside `#for`, `$v` and `$v.field` are
  the current element.
- `#for v in $xs { … }` emits its body once for each element of `$xs`.
  `#for v in $xs[,] { … }` puts a `,` between the copies, as an argument list needs. A list
  of declarations or variants needs none, since each copy ends its own line.
- `#if $x { … } #else { … }` emits the first body when `$x` is present, an optional that
  matched or a repetition with at least one element, and the `#else` body otherwise.
  `#if !$x` is the opposite. An `#if` whose condition does not begin with `$` or `!$` is a
  build-flag `#if` (§12.10): the macro emits it as written rather than deciding it.
- A line break in `expand` ends a statement, as it does anywhere else in Dazzle source.

A `$x` that nothing captured, or a `#for` over a capture that is not a repetition, is an
error in the macro's declaration (DZ0606). (D-0075)

## 12.4 Hygiene

Names in an expansion follow four rules. Together they make a macro safe to use without
reading its body. (D-0076)

**Locals the expansion introduces are its own.** A `let`, a parameter, a `for` or `case`
binding, or an `or { e -> … }` name written in `expand` cannot be seen by captured code, and
cannot capture a name of the caller's. In `machine`, `next`, `n` and `st` would not collide
with a parameter of the machine named `next`, and `max!(a, 7)` reads the caller's `a` into
§12.1's own:

```dz
macro twice -> stmt {
    pattern { { $body: code } }
    expand {
        let n = 2
        for _ in 0..n {
            $body
        }
    }
}

on start() {
    let n = 10
    twice! {
        println!("n is {}", n)   // the caller's `n`, not the expansion's
    }
}
```

```text output
n is 10
n is 10
```

**Declarations the expansion introduces are ordinary declarations.** Types, functions,
methods, fields, variants and constants written in `expand` are named by the caller like
any others: `ButtonState`, `.step(…)`. Inside the expansion, a type's members are reachable
bare from its methods, as in any method (§7.3). That is how a state body's `t` reaches the
field the machine declared for it.

**Captured code keeps the caller's scope.** That is what lets `$s.body` see `input` and
`btn`.

**Other names in `expand` resolve where the macro is declared**, with that module's view of
what is visible. So an engine's `pub macro` may use the engine's types without its users
naming them. There is no way to build an identifier out of pieces: every name an expansion
introduces is written in it, or captured.

This is the standard hygiene rule, refined for declarations.

## 12.5 Invocation

```dz
#machine ButtonState(ctx: &ButtonCtx) { … }   // declaration position
trace!("entering the loop")                   // statement position
let v = max!(a, b)                            // expression position
```

**A macro's kind decides how it is invoked**, so each macro has one spelling:

- An **`expr` or `stmt` macro** reads like the call it stands for: `name!`, then one
  bracketed group, `( … )`, `[ … ]` or `{ … }`. So `max!(a, b)`, `count![xs]`,
  `log!("warn", …)`. An `expr` macro goes wherever an expression may be, a statement
  included. A `stmt` macro goes where a statement may be, as the whole statement.
- A **`decl` macro** reads like the declaration it writes: `#name`, then everything up to
  the end of the line, outside brackets. So `#machine`'s braces run over as many lines as
  they need. It is invoked where a declaration may be, at module level or in a body.

A dependency's `pub macro` is reached through the dependency (§3.2): `dep::max!(a, b)`,
`#dep::machine …`. The pattern is matched against everything after the name, the brackets
of a `name!` invocation included.

- A name that is no macro in scope is an error (DZ0601).
- A macro invoked in another kind's spelling is an error that says which one to write
  (DZ0610): `#max(a, b)` for an `expr` macro.
- A macro invoked where its kind cannot go is an error (DZ0603): `constant!(…)`
  as a value, of a `decl` macro. `#name` begins nothing in an expression, so `let x = #d Foo` is
  `DZ0201`.

**The intrinsics are the compiler's own macros.** `#file`, `#line`, `#location` and the rest
(§12.7) are written with `#`, since they stand for a value rather than a call, and so is
`#profile(name) { … }`, which stands around a block. The formatting
macros, `println!` and its family (§12.9), read like a call and take `!`. Their names are
reserved (§12.8), and the other spelling of any of them is an error (DZ0217).

**The invocation is replaced by its expansion:** declarations where the invocation was,
statements into the enclosing block (opening no scope, as a statement `#if` does), and an
expression in place. An expansion may itself invoke macros, which expand in turn, up to a
depth of 64 and to 131,072 tokens written by them in all (DZ0605). An expansion may not declare
a macro (DZ0608). (D-0009, D-0077)

## 12.6 Errors inside macros

**An invocation that does not fit the pattern** is an error at the first token that does
not fit, saying what the pattern expected there (DZ0602). Where the pattern wants code, an
`expr`, a `type` or an `ident`, and there is none, the error is the one that code gives
anywhere: `DZ0203` for an expression, `DZ0204` for a type, `DZ0201` for a name.

**A macro may reject an invocation deliberately** with `#error` in its `expand` (DZ0604).
`#error(message)` reports at the invocation's name, and `#error($x, message)` at the tokens
`$x` captured:

```dz error=DZ0604
macro point -> decl {
    pattern { $name: ident $( ( $fields: [,]ident ) )? }
    expand {
        #if !$fields {
            #error($name, "a point needs its fields")
        }
        struct $name {
            #for f in $fields {
                $f: f32
            }
        }
    }
}

#point Vec3(x, y, z)
#point Origin          // error[DZ0604]: "a point needs its fields", reported at `Origin`

on start() {}
```

**A diagnostic points where its code was written.** (D-0079)

- A mistake inside captured code, such as a state's body, is reported there, in the user's
  own text, as if no macro were involved.
- A mistake in code the macro wrote is reported at the invocation's name, with a note naming
  the macro: "in expansion of `#machine`".
- An expansion that copies a capture to several places reports a mistake in it once. A
  parameter it copies is unused only if every copy leaves it unused (DZ0406).
- A warning about a local the macro introduced is the macro author's to fix, and is not
  shown at the invocation.

`dz expand file.dz` prints the file with every invocation replaced by its expansion. It is
the first tool to reach for when a macro does not do what was meant.

## 12.7 Compiler intrinsics

Intrinsics are the macros the compiler provides, written with `#` (§12.5) where an
expression or a parameter's default may be. Unlike a user macro, an intrinsic is resolved
during checking, since what it produces depends on where it ends up. Each becomes a constant
in the generated C.

| Intrinsic | Type | Is |
|---|---|---|
| `#file` | `&str` | the source file of the current call site |
| `#line` | `u32` | its line |
| `#column` | `u32` | its column |
| `#function` | `&str` | the enclosing function's name |
| `#module` | `&str` | the enclosing module's name |
| `#location` | `SourceLocation` | all four: `{ file, function, line, column }` |

**Used as a parameter's default value, an intrinsic is evaluated at the caller's
location**, as Odin's `#caller_location` and C++20's `std::source_location` are. So a
defaulted `#location` is the call's own position:

- its line and column are the call's;
- its `function` is the caller's name as Dazzle spells it, `Counter::bump` for a method;
- `#module` is the caller's module.

`#file`, and a location's `file`, name the path relative to the root project's directory,
`src/main.dz`, however `dz` was given the project's path. A file outside that directory is
named with `..`: `../shared/src/grid.dz`. (D-0048)

```dz
pub fn assert(cond: bool, msg: &str = "", loc: SourceLocation = #location) {
    if !cond {
        panic!("assertion failed: {}", msg, loc)   // reports `loc`, the caller's line (§9.8)
    }
}

fn update() {
    assert(dt > 0, "bad delta time")   // loc is update()'s line, not assert()'s
}
```

**A location is a constant of the program, and its fields are read-only** (T-0625). Each
is built in advance, and the generated C holds one as that constant's address, so a
location costs nothing at run time: passing one on, as `index` does to the panic it may
make, is a pointer in a register. Assigning to one of its fields, `l.line = 5`, is an
error (`DZ0507`); `#location` takes another. A location no `#location` made, a field's
default, names no place: its `file` and `function` are empty, and its `line` and `column`
are 0.

**`#load` and `#load_bytes` put a file in the program**, as Rust's `include_str!` and
`include_bytes!` and Zig's `@embedFile` do: a level, a table of creatures, a shader, an
icon.

| Intrinsic | Type | Is |
|---|---|---|
| `#load("path")` | `const &str` | the file's text, read when the program is built |
| `#load_bytes("path")` | `const &[]u8` | the file's bytes, read the same way |

```dz
const BREEDS: &str = #load("../data/breeds.txt")   // beside `src`
const ICON: const &[]u8 = #load_bytes("../art/icon.png")
```

- The path is a string literal, plain or raw (DZ0918). It is read from the directory of the
  source file that names it, so a project builds the same from wherever `dz` is run.
- A file that cannot be read is an error that says where it was looked for (DZ0919).
- `#load` of a file that is not UTF-8 is an error (DZ0920); `#load_bytes` takes any file.
- The text is the file's exactly: its line endings, and a byte order mark if it has one.
- What either gives is static, so it may be kept anywhere a `const &str` or a `const &[]T`
  may (§5.3), a constant's value or a field's default among them.
- It costs nothing when the program runs: the bytes are in the program. So a program built
  for a place with no file system, a browser, has them too.
- A loaded file is an input of the module that loads it: editing the file builds that
  module again, as editing its source does.

**`#expr_text(e)`**, a `&str`, is the source text of the expression `e` as written. It lets
an assertion macro print `assert(hp > 0)` rather than `assert(false)`.

**`#placement`**, a `^mut Allocator`, is where the value this function makes is placed
(§14.6). It is how one of `std`'s containers learns where the compiler put it, so that it
can take its memory from there. (D-0091)

- In a constructor, it is where the value being made goes.
- In a function returning something that owns memory, it is where the result goes.
- Anywhere else, it is the heap.
- It is read only in `unsafe` (DZ0528), since nothing checks what is done with the
  allocator.
- It is read only in a body. Unlike the intrinsics above it is not the caller's, so a
  parameter's default cannot be it (DZ0579).
- It is `std`'s alone, as the allocators are (§14): outside `std` it is an error (DZ0917).

**`#profile(name) { … }` runs its block, and times it** in a build with `--profile`, as one of the
program's zones (§16.7). It is the one intrinsic that is a statement, and gives no value.
(D-0198)

- `name` is a `const &str` of any kind: a literal, a constant, a parameter, a call's result.
- The block is an ordinary one. What it declares is its own, and `return`, `or return`, `break`
  and `continue` leave it as they leave any other, a labelled loop around it included.
- Without `--profile` it is that block and nothing else: the same moves, the same drops and the
  same C. The name is checked in every build, and worked out only with `--profile`.
- It goes where a statement goes, `defer` included. In an expression it is an error (DZ0203), as
  any other statement is, and so it is as the value a block ends in or among a module's
  declarations (DZ0603).
- `dz expand` leaves it as it is written, since it is not a macro's invocation (§12.5).

## 12.8 Attributes

An attribute, `#[name]` before a declaration, tells the compiler something about it:

```dz
#[test]         fn test_buffer_grows() { ... }
#[bench]        fn bench_push() { ... }
#[thread_local] static SEED: u64 = 1
```

Attributes share the `#` sigil with `decl` macros and intrinsics on purpose, because they
are the same kind of thing: **`#` means "the compiler does something here at compile
time."** An attribute is a macro in attribute position: `#[derive(Serialize)]` is a
compile-time transform on the declaration after it, no different in kind from `#machine`.
What reads like a call, an `expr` or `stmt` macro or a formatting macro, is `name!` instead,
so that it looks like the call it stands for. (D-0002)

The forms are told apart by their first tokens, so the parser never has to guess:

| Form | Position | Meaning |
|---|---|---|
| `#[name]`, `#[name(...)]` | before a declaration | attribute |
| `#if`, `#else` | around declarations, members, statements or a `switch`'s cases | build-flag conditional (§12.10) |
| `#name …`, `#dep::name …` | declaration position, at module level or in a body, to the end of the line | `decl` macro invocation (§12.5) |
| `name!(…)`, `name![…]`, `name!{…}`, `dep::name!(…)` | expression or statement position; one bracketed group | `expr` or `stmt` macro invocation (§12.5) |
| `#file`, `#location`, `#expr_text(…)`, … | expression or default-argument position | intrinsic, a built-in macro (§12.7) |
| `#profile(name) { … }` | statement position | intrinsic around a block (§12.7) |
| `println!(…)`, `format!(…)`, … | expression position, which includes a statement | formatting, a built-in macro (§12.9) |

`!` after a name is an invocation and nowhere else. As a prefix it is "not", and in `!->`
"fallible" (§7.2, §9); neither can follow a name.

**The intrinsics' names are reserved, and so is `error`**, which `#error` (§12.6) uses. A
macro may not be called `file`, `line`, `column`, `function`, `module`, `location`,
`expr_text`, `placement`, `load`, `load_bytes`, `profile`, `print`, `println`, `eprint`, `eprintln`,
`log_debug`, `log_info`, `log_warn`, `log_error`, `panic`, `format` or `error` (DZ0607).

**Every attribute is one the language defines, written where it applies.** (D-0060)

- An attribute the language does not have is an error (DZ0314). A misspelled `#[tset]`
  accepted in silence would leave a test out of every run, and nothing would say so.
- So is a known attribute on a declaration it does not apply to, with arguments it does not
  take, or written twice (DZ0315).

| Attribute | On | Meaning |
|---|---|---|
| `#[test]` | a function at module level | a test `dz test` runs, with many values of each of its parameters, if it has some (§17.3) |
| `#[bench]` | a function at module level | a benchmark `dz bench` times |
| `#[thread_local]` | a `static` | one variable per thread (§7.7) |
| `#[inline]` | a function or a method with a body | its body is visible to every module that calls it, and an optimised build inlines every call to it (§16.5) |
| `#[main_thread]` | a function, a method, a constructor, or a function type | it runs on the main thread only, since it touches a plain static or C that is not thread-safe; held to the body as a `kills` clause is (§22.5) |
| `#[no_heap]` | a function or a method with a body | nothing it does, and nothing it calls, allocates on the heap; checked against placement's decisions (§14.6, D-0144) |
| `#[no_return]` | a function or a method with a body, that gives nothing and is no trait's, `virtual` or `override` | it never comes back to its caller, so a call to it may stand where a value is needed (below) |
| `#[review("…")]` | a function at module level | what makes it safe to call is still to be decided, and the text says what: a call from another module is an error that gives the text (DZ0327), and checking its own module warns once for each such function (DZ0328), so the warnings are the review still to do. `dz bind` writes it (§15.2, D-0173) |
| `#[flags]` | an enum | its value is any combination of its variants, each zero or one bit, made with `.{ .A, .B }` and tested with `has` (§7.4, D-0175) |
| `#[export]`, `#[export(c)]` | a function at module level, in a module that builds a library | C calls it, by its own name, through the header the build writes (§15.5) |
| `#[not_inherited]` | a trait | it describes a whole value, so a derived struct that adds fields implements it itself rather than inheriting its base's (§7.3) |
| `#[parallel]` | a function or macro of `std` | what it runs, runs at the same time, and is checked by §22.3's rule; `std`'s own, never written in a program. A `parallel { … }` block and a `parallel for` need none: they are the keyword's (D-0118, D-0120) |

**A `#[no_return]` function never comes back.**

```dz
#[no_return]
fn die(why: &str) {
    eprintln!("error: {}", why)
    Process::exit(1)
}

fn port(text: &str) -> i32 {
    return text.parse_i32() or die("no such port")
}
```

- A call to it stands where a value of any type is needed, as `panic!` does: after an `or` (§9.4), as an
  arm of a `switch` or an `if`, and at the end of a function that returns something.
- **It is held to its body.** A `return` in it, or a path that reaches its end, is an error (DZ0937):
  every path ends in `panic!`, `Process::exit`, a `loop` with no `break`, or a call to another
  `#[no_return]` function. What an `#if` leaves out does not count.
- It has no result to write, so a `-> T` or a `!->` on one is an error, and so is the attribute on a
  trait's method, its implementation, or a `virtual` or `override` one, where a call may reach another
  body (DZ0315).
- What is alive at the call is not dropped, as at a `panic!`.
- Passed as a value it is a plain `fn(…)`, and a call through the value is one that comes back as far as
  the compiler knows.

**`#[inline]` changes where a body is compiled and how it is called, never what it does.** (D-0107)

- A module is compiled on its own. Without the attribute, a call from another module is a
  call even in an optimised build, unless the function is small. An optimised build copies a
  small function into its callers, and the C compiler inlines it if it judges that worth it
  (§16.1).
- With the attribute, the body is written where every caller sees it, and an optimised
  build inlines every call to it, as Rust's `#[inline(always)]` does. The C compiler is not
  asked whether the function is worth it.
- A function that can reach itself through calls to `#[inline]` functions cannot be inlined
  into itself, so its calls are left to the C compiler to decide.
- A debug build inlines nothing either way.
- On a function with no body to show, such as a trait method without a default, a
  body-less `virtual fn` or an `extern fn`, it is an error (DZ0315).

It suits a small function called often, from other modules or from a loop: `String::len`,
`hash_combine`, an iterator's steps. A large one is copied into every caller, which makes the
program bigger, and can make it slower. An optimised build also links with link-time
optimisation where the toolchain supports it, which inlines across modules without the
attribute, where the C compiler judges a call worth it. `#[inline]` is how to say every call
is.

**Attributes this specification describes but the compiler does not build yet** are errors
that say so (DZ0316), rather than being accepted and doing nothing: `#[align(n)]`,
`#[packed]`, `#[deprecated(…)]`, `#[derive(…)]` (§12) and `#[raw]` (§7.5). Conditional compilation is `#if` (§12.10), not an attribute.

## 12.9 Format strings

Formatting is neither string interpolation nor varargs: it is a set of macros the compiler
checks. **`print!`, `println!`, `eprint!`, `eprintln!`, `format!`, `panic!` and the log's four are
the compiler's own macros** (§12.5, §12.7). Each takes a **string literal** as its format string,
then the values it names, and the compiler parses the literal where it is written.

| Macro | Writes the text |
|---|---|
| `print!`, `println!` | to standard output; `println!` adds a line break. Into a pipe or a file it is held until much is written or the program ends: `io::flush()` sends it out now (§14.4) |
| `eprint!`, `eprintln!` | to standard error, the same way, for diagnostics that must not mix with a program's output |
| `format!` | into a new `String` |
| `panic!` | as the message the program aborts with (§9.8) |
| `log_debug!`, `log_info!`, `log_warn!`, `log_error!` | to the program's log, with where it is written: the log, below |

```dz
println!("player {} has {} hp", name, hp)
println!("{:.2}", elapsed)          // 2 decimal places
println!("{:x}", flags)             // hex
println!("{:6} {:08x}", score, id)  // 6 columns; 8 hex digits, zero-filled
println!("{:<8}{:>8.2}", name, price)  // at the left of 8 columns; at the right, with decimals
println!("{{literal braces}}")
```

**The format string is parsed at compile time.** An argument-count mismatch, an unknown
format spec, an argument whose type has no `Format` implementation, and a format string that
is not a literal are all compile errors pointing at the offending `{}` (DZ0526). There is no
runtime garbage, and no `printf` mismatch that corrupts the stack. The macros are spelled
with `!` because they read like a call: `println("…")` without it names nothing (DZ0301), and
the error says to write `println!`.

**The spec set is deliberately small**, and each spec names the kind of value it suits:

| Spec | Writes | Suits |
|---|---|---|
| `{}` | the value, in its natural form; a float as the shortest digits that read back to it, in plain decimal | anything formattable |
| `{:x}` / `{:X}` | hex, lower / upper case | integers |
| `{:.N}` | `N` digits after the point | floats |
| `{:N}` | at least `N` characters, padded with spaces | anything formattable |
| `{:<N}` / `{:>N}` | the same, at the left / at the right of them | anything formattable |
| `{:0N}` | at least `N` characters, padded with zeros after the sign | numbers |
| `{:p}` | the address, in hex after `0x` | pointers |
| `{{` / `}}` | a literal brace | — |

**A float under `{}`** is written as the shortest decimal digits that read back to the same
value, in plain decimal with no exponent, and with no point when it is whole: `1`, `0.1`,
`0.30000000000000004` for `0.1 + 0.2`, `1000000000000000000000` for `1e21`, as Rust's `{}`
writes them. An `f32` is written as an `f32`, so one that holds 0.1 is `0.1`, not the digits of the
`f64` it widens to. Infinities and NaN are `inf`, `-inf` and `NaN`, which `parse_f32` and
`parse_f64` read back too, and negative zero is `-0`. `{:.N}` writes `N` digits after the point, rounded. (D-0101)

**A width comes first and combines with the rest**: `{:8x}`, `{:08X}`, `{:10.3}`,
`{:010.3}`.

- A width is a least, never a most: a value longer than its width is written whole.
- It counts characters, not bytes, so `{:6}` lines up `"héllo"` with `"hello"`.
- A number is right-aligned in it, and anything else left-aligned, which is what a column of
  names and scores wants.
- A width of `0` is an error, and so is a `0` with no width after it, `{:0x}` (DZ0526).
- `<`, `^` and `>` before the width put the value at its left, in its middle or at its right,
  `{:<8.2}`, `{:^8}`, `{:>8}`, and need a width after them. In the middle, a space that cannot be
  shared goes after the value: `{:^6}` of `"abc"` is `" abc  "`. Zeros go before a number, so
  `{:<08}` and `{:^08}` are errors, while `{:>08}` is `{:08}`. The width is at most 128 characters
  under `^`, and under `>` for what is not a number, since the value is kept until its length is
  known. (D-0212)

```dz
println!("{:10}{:6}", "ada", 1250)      // "ada         1250"
println!("{:06} {:05.1}", -42, 2.25)    // "-00042 002.2"
println!("[{:<9}][{:^9}][{:>9}]", "ada", "ada", "ada")    // "[ada      ][   ada   ][      ada]"
```

**The arguments are evaluated as a call's are** (§7.2): left to right, all of them before
anything is written. A temporary one of them makes lives until the text is written. An
argument is read, never moved: `println!("{}", name)` leaves `name` where it was. A value of plain
data is written as it was where it stands, `1 2` for `println!("{} {}", n, inc(&mut n))`. Any other
is given as a reference, as to a call that reads it, so a later argument that changes it changes what
is written.

**Text you keep is a `String`.** `format!` builds a new `String`, which the compiler places
like any other value (§14.6):

```dz
let hud = format!("Score {}   Lives {}", g.score, g.lives)
```

None of these macros takes an argument by name (§7.2): `format!` takes no allocator, since
its text is placed like any other value.

**`Format` is how a value writes itself.** Anything that implements the trait can be an
argument. In `std`, the numbers, `bool`, `char`, `&str`, `&cstr` and `String` implement it,
and a reference is written as what it refers to. A type of your own implements it to be
formatted too:

```dz
pub trait Format {
    fn format(&self, f: &mut Formatter)
}
```

```dz
struct Point {
    pub x: f32
    pub y: f32
}

impl Format for Point {
    fn format(&self, f: &mut Formatter) {
        f.write_str("(")
        self.x.format(f)
        f.write_str(", ")
        self.y.format(f)
        f.write_str(")")
    }
}

on start() {
    let position = Point{ x: 1.5, y: -2 }
    println!("at {}", position)        // "at (1.5, -2)"
    println!("[{:12}]", position)      // "[(1.5, -2)   ]"
}
```

**`std`'s containers write what they hold**, each element by its own `Format`, so one is an argument where its
elements could be (r556):

| Written | What |
|---|---|
| `[1, 2, 3]` | a `List` and a `Deque`, in order |
| `{1, 2, 3}` | a `HashSet`, in the order a loop walks it, which is none in particular, and a `BitSet`, in increasing order |
| `{sword: 10, bow: 7}` | a `HashMap`, in the order a loop walks it |

- A text in one is written as it is, with no quotes: a list of `"a, b"` is `[a, b]`.
- A width is the whole container's, as for any type with its own `Format`, and the rest of a spec is given to
  each element: `{:.1}` of a list of floats is `[1.0, 2.5]`.

```dz
let wave: List<i32> = [3, 5, 8]
println!("wave {}", wave)          // "wave [3, 5, 8]"
```

A `Formatter` takes text with `write_str` and `write_char`, and says what the placeholder
asked for: `hex()` and `upper()` for `{:x}` and `{:X}`, `precision()` for `{:.N}`, and
`width()` and `fill()` for `{:N}` and `{:0N}`.

- On the built-in kinds, a spec must suit the value, as in the table above.
- On a type with its own `Format`, a spec is that implementation's to interpret, except the
  width, which needs no help. The value is padded as a whole, after whatever it wrote, so
  `{:12}` puts `(1.5, -2)` in twelve columns and leaves the numbers inside it as they are.
- `Formatter::stdout()` and `Formatter::stderr()` write to a stream, and
  `Formatter::string(&mut text)` appends to a `String`, for code that formats a value without a
  format string. The last is an `unsafe fn` (§5.2): `text` must outlive the formatter, and not
  be moved while it is used.

**A pointer is written as what it points at**, as a reference is. It goes one level down, so
what it points at must have a `Format`, and a spec applies to that: `{:x}` of a `^i32`
writes the integer in hex. A null pointer is written `null`. The pointer's own address is
what `{:p}` writes, in hex after `0x` on every platform, padded by a width as a number is and
never with zeros:

```dz
println!("aiming at {}", target)        // the `^Enemy`'s Enemy, by its own `Format`, or `null`
println!("{:p} {:p}", target, other)    // two addresses, to see whether they are one
```

This is the formatting macros' doing, not an implementation of `Format` for pointers: a type
parameter bounded by `Format` is not satisfied by a pointer.

**A function of one's own that takes a format string is a macro** (§12.1). A format string
is checked only where it is written in one of these. So a wrapper hands its literal on to one
of them, where it is checked against the arguments exactly as the caller wrote them:

```dz
macro say -> stmt {
    syntax Arg { $value: expr }
    pattern { ( $who: literal , $fmt: literal $( , $args: [,]Arg )? ) }
    expand {
        print!("{}: ", $who)
        println!($fmt #for a in $args { , $a.value })
    }
}

say!("guard", "hp is {} of {}", hp, max_hp)   // a missing argument is reported at this string
```

**The log** is what a program says of itself, by how much it matters: `log_debug!`,
`log_info!`, `log_warn!` and `log_error!`, each a line, with no line break of its own.

```dz
log_info!("loaded {} levels", levels.len())
log_warn!("no save to load")     // on standard error: warn: no save to load (src/main.dz:12:5)
```

- **`--log LEVEL` picks the least a build says**: `dz run --log debug`, and `build`, `test` and
  the rest; `debug`, `info`, `warn` or `error`. Without it a build of any mode says `info` and
  above. Each level is a flag of `std` (§12.10), `LOG_DEBUG` to `LOG_ERROR`, which `--log`
  turns on.
- **A call below the level is not in the program.** Its arguments are not evaluated, and
  nothing of it is in the C. It is still checked, and what it would do to the values it is given
  counts: one that moves a value has moved it at every level. So a program that builds at one
  level builds at all of them.
- **Where it was written is with it**: the invocation's own line, unless a `SourceLocation` is
  passed as the last argument, after the format arguments, as to `panic!` (§9.8).
- **`Log::set_sink` sends the log somewhere else**, to a game's own console: a function given each
  line, its level and its place. It is called on the thread that logged, so by two at once when
  two do, with one whole line each time, and one line of the log never mixes with another. A line
  logged inside it goes to standard error, not back to it. `Log::stderr`, with the same
  parameters, is what the log uses before it is told otherwise.

  ```dz
  static LINES: Mutex<List<String>> = Mutex<List<String>>(List<String>())

  fn to_console(level: LogLevel, text: &str, at: SourceLocation) {
      LINES.lock().get_mut().push(format!("{}: {}", level, text))
      Log::stderr(level, text, at)
  }

  on start() {
      Log::set_sink(to_console)
      log_info!("ready")
  }
  ```
- **A panic is the log's last line**, as `LogLevel::Panic`, above `error` (§9.8).
- **It allocates nothing of the program's**, so a `#[no_heap]` function (§14.6) may log. A line of
  more than 512 bytes is kept by the runtime, in memory of C's, until it has been written.
- With the profiler on, the lines are kept too, and `Profile::log` reads them (§16.7).
  (D-0199)

**Nothing of the format string is left to parse when the program runs.** An invocation
lowers to its arguments, evaluated and kept as a call's are, then for each placeholder the
text before it, its spec, and a direct call to the argument's own `Format::format`. There is
no vtable, so a generic implementation serves as well as any, and `print!` writes straight to
the stream, with no `String` in between. (D-0073, D-0080, D-0082)

`error(…)` (§9.1) checks its format string the same way, and formats its message as
`format!` does, into a `String` placed where the caller keeps the error (§9.2).

Interpolation (`"hp is {hp}"`) is deliberately absent for now. It hides a name lookup inside
a literal, which complicates the lexer, the editor's rename, and macro capture. It can be
added later as pure sugar over this.

## 12.10 Compile-time conditionals

`#if` keeps code in a build or leaves it out, by **build flags**:

```dz
#if TRACK_MEMORY {
    static TRACKER: Tracker = Tracker{}
}

fn note_allocation(p: ^mut u8, size: usize, loc: SourceLocation = #location) {
    #if TRACK_MEMORY {
        unsafe { TRACKER.record(p, size, loc) }
    }
}

#if OS_WINDOWS {
    fn open_window() { … }
} #else #if OS_LINUX || OS_MACOS {
    fn open_window() { … }
} #else {
    fn open_window() { panic!("no window on this platform") }
}
```

- **Where**: around declarations, around a type's fields and methods, around statements, and
  around the cases of a `switch`, its `default` among them. A statement branch opens no scope:
  its statements belong to the enclosing block. The cases kept are the `switch`'s, and are what
  must cover the subject (§10.3). `#if` is never an expression; a value that depends on a flag
  is an ordinary `if` on a `const`.
- **Conditions** are flags joined by `!`, `&&` and `||`, with parentheses. A flag is on or
  off; nothing is compared.
- **Only registered flags exist.** An unknown name is an error (DZ0309), never "off", so a
  misspelt `#if DEBUGG` cannot silently compile nothing. The compiler defines, in every
  package: `DEBUG`, `RELEASE` and `SHIPPING`, from the build mode; and `OS_WINDOWS`,
  `OS_LINUX`, `OS_MACOS`, `OS_WEB`, `POINTER_32` and `POINTER_64`, from the target. A
  package registers its own under `[flags]` in its `dazzle.toml` (§3.1), each off unless its
  `default` says otherwise, and may not reuse a built-in name.
- **The target**: a build is for the machine `dz` runs on, or for the web, a browser,
  whatever machine builds it. The command says which with `--target web` (or the host's
  name, `--target windows`), else the root manifest's `[build] target = "web"` (§3.1). So a
  web game's `dz run`, and the editor, are for the web with nothing typed. Exactly one `OS_`
  flag is on, the target's, and exactly one `POINTER_` flag, its pointer width, which is
  `usize`'s: `POINTER_32` on the web, `POINTER_64` on every desktop `dz` builds for. Width
  is tested by these, never by the operating system. Code that needs no `#if` may test
  `sizeof(usize)`, a constant. A manifest's `target.<os>` tables follow the target too
  (§15.1). (D-0157)
- **Whose flags**: a package reads its own flags bare, and a dependency's through the
  dependency: `#if engine::PROFILE`. A package's flags are turned on by what depends on it
  (`engine = { path = "…", flags = ["PROFILE"] }`), or from the command line for one build:
  `dz run --flag CHEATS`, `--flag engine::PROFILE`. The standard library's `TRACK_MEMORY` is
  `--track-memory` or `[build] track_memory = true`, its `LOG_DEBUG`, `LOG_INFO`, `LOG_WARN` and
  `LOG_ERROR` are `--log`'s (§12.9), and its `PROFILE` is `--profile`, which
  also times the program (§16.7).
- **The inactive branch is parsed, not checked.** It is formatted and shown by the editor,
  but never resolved or type-checked, so it may name what exists only on another platform or
  under another flag. The cost is that a branch nobody builds can rot unnoticed; the gain is
  that platform code can be written at all. (D-0048)

## 12.11 When macros expand

**Macros expand on syntax alone**: after a module is parsed and its `#if`s are decided
(§12.10), and before any name in it is resolved. A macro sees tokens, never types. So:

- an expansion depends only on the invocation and the macro, and each module is expanded on
  its own;
- the editor can parse an invocation as it is typed;
- a macro can never observe the order in which the compiler happens to check things.

What that gives up is a macro asking questions of a type: a macro cannot be handed `T` and
iterate `T::fields`. A macro that generates code for each field, such as serialization or an
editor's inspector, takes the declaration itself and reads its fields from the tokens
(§13.4). Code generic over a type it does not declare goes over its fields with a `#for` that
is not a macro, written out once the type is known (§13.6). (D-0074)
