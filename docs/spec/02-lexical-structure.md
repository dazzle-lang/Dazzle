# 2. Lexical structure

The existing Odin lexer already implements much of this; it will be ported to Rust (§17)
with the rules below as its specification.

## 2.1 Source encoding

Source files are UTF-8. A UTF-8 BOM is permitted and stripped. UTF-16 files are rejected
with a diagnostic telling the user to convert. `\r\n` and lone `\r` are normalised to `\n`
before lexing, so column numbers are always measured in the normalised text. `[DECIDED]`
File extension: `.dz`.

## 2.2 Terminators

Dazzle is newline-terminated. A newline emits a `TERMINATOR` token, as does `;`.
Consecutive terminators collapse into one, and terminators are suppressed:

- immediately after an infix or prefix operator (`+`, `=`, `,`, `&&`, …),
- immediately after an opening `(`, `[`, or `{` that begins an expression or argument list,
- immediately before a closing `)` or `]`.

That is what lets a call wrap across lines without a continuation character:

```dz
let view = Mat4::look_at(Vec3{ x: 0, y: 2, z: 5 },
                         target,
                         Vec3{ x: 0, y: 1, z: 0 })
```

Semicolons are legal but never required, and `dz fmt` removes them. `[PROPOSED]`

## 2.3 Comments

```dz sketch
// line comment
/* block comment /* which nests */ still a comment */
/// doc comment, attaches to the next declaration, surfaced by the LSP on hover
```

Nested block comments are supported. `[DECIDED]`

## 2.4 Identifiers

An identifier begins with a Unicode `XID_Start` character or `_`, and continues with
`XID_Continue` or `_`. Identifiers are compared by exact code points; no normalisation is
performed, so `aá` written two different ways are two different identifiers. The formatter
warns on non-NFC identifiers. `[PROPOSED]`

## 2.5 Literals

**Integers.** `42`, `1_000_000`, `0xDEAD_BEEF`, `0o755`, `0b1010_1010`. Underscores are
separators and may not lead or trail. A malformed prefix (`1x42`, `0xx35`) is a diagnostic,
not two tokens.

**Floats.** `3.14`, `1_000.5`, `1e9`, `2.5e-3`. A second `.` in a numeric literal
(`4.535.346`) is a diagnostic that reports the full malformed span rather than silently
lexing a member access — this is already what the Odin lexer's `has_multiple_dots` flag
does, and it should be preserved.

**Suffixes.** `10i8`, `20u32`, `1.5f32`, `1.5f64`, plus the shorthand `1.5f` for `f32`.
A suffix **is** the literal's type, wherever it is written: `let n = 5u8` is a `u8`,
`300u8` does not fit, and `5u8` where a `u16` is wanted is a mismatch rather than a
conversion. An integer with a float suffix (`2f32`) is a float. `[DECIDED]`

**Default types.** An unsuffixed integer literal is `i32`; an unsuffixed float literal is
`f64`. `[DECIDED]`

This default applies **only where there is no context to type the literal**, which in
practice is rare. `pos.x = 1.5`, `lerp(a, b, 0.5)` and `let t: f32 = 1.5` are all `f32`,
because the literal is untyped until the surrounding expression types it (below), and so is
`let x = 1.5` when `x` is first used as an `f32`. So the `f64` default costs an `f32`-heavy codebase almost
nothing while matching what every other language does.

Literals are *untyped* until they meet a context that types them, so `let x: u64 = 5` and
`let y: f32 = 1` are both fine and neither is a cast. Overflow at the point of typing is a
compile error: `let b: u8 = 300` does not compile.

**A binding of a bare number takes the type its first use wants.** `let k = 7` and
`for t in 1..20` bind a number with nothing beside it to type it, and the binding takes its
type from its first use, in the order of the source, that wants a number type: an argument,
a `return`, an annotated `let`, an assignment to or from it, the other side of an operator,
or arithmetic of such bindings and numbers alone, `take(t + 1)`. The number is then that
type, as if it were written there, `let k: u64 = 7` or `for t in 1u64..20`, so it must fit
it. A later use that wants another type is a mismatch, said from the first. A binding no use
types has the default. An index does not type one, since it takes any integer, and neither
does a use inside a closure. A range takes an integer type only, and a `let` of an integer
any number type, as `let x: f64 = 7` does; a float stays a float. Only a binding of the
number itself: `let b = k` has `k`'s type. `[DECIDED — T-0475]`

```dz
fn take(t: u64) -> u64 { return t }

let mut s: u64 = 0
for t in 1..20 {
    s += take(t)       // `t` is a `u64`: its first use wants one
}
let k = 7
s += take(k + 1)       // `k` is a `u64` too
let n = 2
let i: i32 = n
let m = take(n)        // DZ0501: `n` is `i32`, from its first use
```

A method called on a literal, or on arithmetic of literals alone, has nothing else to type
it, so it takes the default: `5.hash()` is an `i32`'s, `(3 - 3).sign()` too, and
`(-2.5).abs()` an `f64`'s. `[DECIDED — D-0134]`

**Characters.** `'a'`, `'\n'`, `'\u{1F600}'`. A `char` is a Unicode scalar value, 32 bits.

**Strings.** `"hello"` with escapes `\n \r \t \\ \" \0 \xNN \u{...}`. A newline inside a
non-raw string literal is a diagnostic, and the lexer must recover by ending the string at
the line break rather than swallowing the rest of the file — that is the bug the current
`main.dz` sample is exercising.

Raw strings use backticks: `` `C:\path\no\escapes` ``. Multi-line raw strings are allowed.
A raw string ends at the next backtick, so one that holds a backtick is written between
hashes, `` #`scale by `gain``# ``, and ends only at a backtick followed by as many `#` as
opened it: `` ##`…`## `` holds `` `# ``. Nothing in a raw string is an escape or is trimmed.
`[DECIDED — D-0159]`

Interpolation is *not* part of the string literal. `println!("Hello {}", name)` uses
compile-time format-string checking instead (§12.9). `[PROPOSED]`

## 2.6 Operators and punctuation

```
+   -   *   /   %          arithmetic
+=  -=  *=  /=  %=         compound assignment
&=  |=  ^^=  <<=  >>=      compound assignment, bitwise (§11.1)
==  !=  <   >   <=  >=     comparison
&&  ||  !                  logical
&   |   ^^  ~   <<  >>     bitwise   (^^ is xor; ^ is reserved for pointers)
&   &mut                   reference formation
^                          pointer type / dereference
=                          assignment
.                          member access (auto-derefs through ^ and &)
::                         scope access (module, enum, associated item, type query)
..  ..=                    exclusive / inclusive range
->                         return type
?                          postfix optional-type suffix (§5.6)
!->                        fallible return marker, in a signature or a function type only (§9)
or                         failure clause (§9.4)
#[...]                     attribute
#                          compiler intrinsic / macro invocation
@                          a tie, in a tie path (§6.7)
$                          macro variable
_                          discard binding
```

`^` is the most contested character in the grammar: it is the pointer sigil (`^T`, `p^`),
which means it cannot also be xor. Xor is therefore `^^`. Odin makes the same trade and it
causes no practical friction. `[DECIDED]`

`?` is postfix and binds to the type name, so access sigils always sit outside it: `^T?`
is a pointer to an optional `T`. This is the one place the language reads right-to-left,
and it is deliberate — access describes how you reach a value, `?` describes the value.
`!` never appears in a type, so `^T!` is not a parse problem; it is not a thing. `[DECIDED]`

## 2.7 Keywords

```
as       break     case     const    continue  defer     else     enum
extern   false     fn       for      if        ignore    impl     import
in       kills     lends    let      loop     macro    module    move      mut      none     null
or       own       pub      return   self      Self      sends    struct
switch   static    tie      trait    true      unreachable         union     unsafe
while    parallel
```

`clone` and `drop` are not keywords: they are the methods of the `Clone` and `Drop` traits
(§6.1), and ordinary names otherwise. `move` is a keyword that nothing uses any more: values
move by default, and `move(x)` is an error saying so (§6.4, D-0106).

Reserved for future use: `async`, `await`, `impl`, `where`, `yield`, `comptime`, `collect`.
