# 2. Lexical structure

This section says how source text becomes tokens: the encoding of a file, where a statement
ends, comments, names, literals, operators and keywords.

## 2.1 Source encoding

A source file is UTF-8 text, with the extension `.dz`.

- A UTF-8 byte order mark at the very start of a file is allowed, and skipped.
- A UTF-16 file is refused with a diagnostic that says to convert it to UTF-8, and so is any
  file that is not valid UTF-8 (DZ0101).
- A line ends at `\n`, at `\r\n` or at a lone `\r`. Each is one line break, so line and
  column numbers are the same whichever ending an editor wrote.
- An invisible character anywhere else is an error (DZ0103): a byte order mark after the
  start, a zero-width space or joiner, a word joiner, or a non-breaking space. The editor
  does not show it, so a line would not read as what the compiler sees.

## 2.2 Terminators

A statement ends at the end of its line; no `;` is needed. Dazzle is newline-terminated: a
line break makes a terminator token, and so does `;`. Several terminators in a row count as
one.

A line break is not a terminator where the line plainly goes on:

- right after an infix or prefix operator (`+`, `=`, `,`, `&&`, `!`, …), which needs an
  operand after it;
- right after an opening `(`, `[` or `{`;
- right before a closing `)` or `]`.

A `;` that is written ends its statement after an operator too: `let x: i32?; next()` is two
statements.

So a call wraps across lines with no continuation character:

```dz
let view = Mat4::look_at(Vec3{ x: 0, y: 2, z: 5 },
                         target,
                         Vec3{ x: 0, y: 1, z: 0 })
```

Two operators may end a line without continuing it. `>` closes a type's arguments, so
`items: List<Item>` ends its line. `^` after a value dereferences it, so `let v = p^` does
too. A range also ends with its line: `let r = 3..` is a range with no end, and the next
line is not its end (§10.4).

Semicolons are legal but never required, and `dz fmt` removes them.

## 2.3 Comments

```dz
// a line comment
/* a block comment /* which nests */ still a comment */
/// a doc comment: it attaches to the next declaration, and the editor shows it on hover
fn hello() {}
```

- A block comment nests, so commenting out code that holds one works. A block
  comment that is never closed is an error (DZ0106).
- A doc comment is `///` and attaches to the declaration, member or variant after it.
  `////` or more is a plain comment.
- A doc comment documents a parameter with Doxygen's `@param name what it is`, and what a
  function gives back with `@return what it is`, one to a line (D-0171). Doxygen's other
  commands, such as `@note` and `@see`, are read too, each also spelled with `\`. The
  editor lays them out, and nothing checks them: prose is still a doc comment.

  ```dz
  /// The area of a rectangle.
  /// @param w its width
  /// @param h its height
  /// @return how much it covers
  fn area(w: i32, h: i32) -> i32 {
      return w * h
  }
  ```

## 2.4 Identifiers

An identifier begins with a Unicode `XID_Start` character or `_`, and continues with
`XID_Continue` characters or `_`. A keyword or a reserved word is not an identifier (§2.7).

Identifiers are compared by exact code points, with no normalisation. So `á` written as one
code point and `á` written as `a` plus a combining accent are two different identifiers.
`dz check` warns on an identifier that is not in NFC form (`DZ0113`), and its fix, which `dz
fix` applies, writes it in NFC.

## 2.5 Literals

**Integers.** `42`, `1_000_000`, `0xDEAD_BEEF`, `0o755`, `0b1010_1010`.

- `_` separates digits. It may not lead, which would make a name, or trail (DZ0112).
- A malformed literal is one diagnostic, never two tokens: `1x42` (DZ0108).
- A digit the base does not have is an error at that digit: `0b102`, `0xx35` (DZ0109).

**Floats.** `3.14`, `1_000.5`, `1e9`, `2.5e-3`.

- A `.` begins a fraction only when a digit follows it, so `0..n` is a range and `1.max(2)`
  a method call.
- A second `.` in a number, `4.535.346`, is an error over the whole literal (DZ0108). It is
  never read as a field access, which would hide the typo.

**Suffixes.** A number may end with its type: `i8`, `i16`, `i32`, `i64`, `isize`, `u8`,
`u16`, `u32`, `u64`, `usize`, `f32` or `f64`, or `f`, short for `f32`: `10i8`, `20u32`,
`1.5f32`, `1.5f`.

- A suffix **is** the literal's type, wherever it is written. `let n = 5u8` is a `u8`;
  `300u8` does not fit; and `5u8` where a `u16` is wanted is a mismatch, not a conversion.
- A float suffix makes an integer a float: `2f32` is `2.0`.
- Any other suffix is an error (DZ0110), and so is an integer suffix on a float, `1.5u8`.
- A hexadecimal literal takes only an integer suffix, since `f` is a hex digit: `0x1f32` is
  the integer `0x1F32`.

**Default types.** An unsuffixed integer literal is `i32`, and an unsuffixed float literal
is `f64`.

A literal is *untyped* until it meets a context that types it, and the default applies only
where nothing does. That is rare: `pos.x = 1.5`, `lerp(a, b, 0.5)` and `let t: f32 = 1.5` are
all `f32`, and so is `let x = 1.5` when `x` is first used as an `f32` (below). So the `f64`
default costs an `f32`-heavy program almost nothing, and matches what most languages do.

Typing a literal is never a cast: `let x: u64 = 5` and `let y: f32 = 1` are both fine. A
literal that does not fit the type it is given is an error: `let b: u8 = 300` (DZ0502).

**A binding of a bare number takes the type its first use wants.** `let k = 7` and
`for t in 1..20` bind a number with nothing beside it to type it. Such a binding takes its
type from its first use, in source order, that wants a number type:

- an argument, a `return`, an annotated `let`, or an assignment to or from it;
- the other side of an operator;
- arithmetic of such bindings and numbers alone, as in `take(t + 1)`;
- the value of a block that ends in it, or in such arithmetic: `{ let w = 2; w }` added to a
  `usize` is a `usize`, as the block is wanted (§10.7).

The number is then that type, as if it were written there (`let k: u64 = 7`,
`for t in 1u64..20`), so it must fit it. A later use that wants another type is a mismatch,
reported against the type the first use gave (DZ0501). A binding no use types has the default
type.

- An index does not type a binding, since it takes any integer, and neither does a use inside
  a closure.
- A range takes an integer type only. The `let` of an integer takes any number type, as
  `let x: f64 = 7` does; a float stays a float.
- Only a binding of the number itself is typed this way: `let b = k` has `k`'s type.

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
let m = take(n)        // error[DZ0501]: `n` is an `i32` from its first use
```

A method called on a literal, or on arithmetic of literals alone, has nothing else to type
it, so the literal takes the default: `5.hash()` is an `i32`'s, `(3 - 3).sign()` too, and
`(-2.5).abs()` an `f64`'s. (D-0134)

**Characters.** `'a'`, `'\n'`, `'\u{1F600}'`. A `char` is a Unicode scalar value, 32 bits.
A character literal holds exactly one character, or one escape (DZ0111).

**Strings.** `"hello"`, with the escapes `\n`, `\r`, `\t`, `\\`, `\"`, `\'`, `\0`, `\xNN`
(two hex digits, `00` to `7F`) and `\u{…}` (one to six hex digits). A character literal
takes the same escapes. Any other escape is an error (DZ0107), and so is `\x80` to `\xFF`,
as in Rust: in C `\xEE` is a byte, but a literal holds characters, so a character past
ASCII is written `\u{…}`, and `"\xEE\x83\x97"`, the UTF-8 of U+E0D7, is `"\u{e0d7}"`.

A line break inside a string literal is an error (DZ0104). The string ends at the line
break, so one missing `"` does not turn the rest of the file into a string.

**Raw strings** are written between backticks: `` `C:\path\no\escapes` ``. Nothing in a raw
string is an escape or is trimmed, and it may run over several lines. (D-0159)

- A raw string ends at the next backtick. One that holds a backtick is written between
  hashes, `` #`scale by `gain``# ``, and ends only at a backtick followed by as many `#` as
  opened it: `` ##`…`## `` may hold `` `# ``.
- A raw string that is never closed is an error (DZ0105).

Interpolation is *not* part of the string literal: `println!("Hello {}", name)` uses a
format string checked at compile time instead (§12.9).

## 2.6 Operators and punctuation

```
+   -   *   /   %          arithmetic
+=  -=  *=  /=  %=         compound assignment
&=  |=  ^^=  <<=  >>=      compound assignment, bitwise (§11.1)
==  !=  <   >   <=  >=     comparison
&&  ||  !                  logical
&   |   ^^  ~   <<  >>     bitwise   (^^ is xor; ^ is the pointer sigil)
&   &mut                   reference formation
^                          pointer type / dereference
=                          assignment
.                          member access (reads through ^ and &)
::                         scope access (module, enum, associated item, type query)
..  ..=                    exclusive / inclusive range; before a type, a pack (§8.7)
->                         return type
?                          postfix optional-type suffix (§5.6)
!->                        fallible return marker, in a signature or a function type only (§9)
or                         failure clause (§9.4)
#[...]                     attribute
#                          compiler intrinsic, macro invocation, #if (§12)
!                          after a name: a macro invocation, max!(a, b) (§12.5)
@                          a tie, in a tie path (§6.7)
$                          a macro variable (§12.3)
_                          discard binding
:   ,   ;                  type annotation, separator, terminator (§2.2)
( ) [ ] { }                brackets
```

A character that begins no token is an error (DZ0102).

**`^` is the pointer sigil, so xor is `^^`.** `^` is a pointer type before a type (`^T`) and
a dereference after a value (`p^`), so it cannot also be xor. Odin makes the same trade.

**`?` is postfix and binds to the type before it**, so access sigils always sit outside it:
`^T?` is a pointer to an optional `T`. This is the one place the language reads right to
left, on purpose: the access says how you reach a value, and `?` says what the value is.
`!` never appears in a type, so `^T!` is not a parse problem; it is not a thing.

## 2.7 Keywords

```
as        break     case      const     continue  defer     else      enum
extern    false     fn        for       if        ignore    impl      import
in        kills     lends     let       loop      macro     module    move
mut       none      null      or        override  own       parallel  protected
pub       return    self      Self      sends     static    struct    switch
tie       trait     true      union     unreachable         unsafe    virtual   while
```

A keyword is never an identifier.

- `clone` and `drop` are not keywords. They are the methods of the `Clone` and `Drop` traits
  (§6.1), and ordinary names otherwise.
- `move` has no use: values move by default, and `move(x)` is an error that says so (DZ0423;
  §6.4, D-0106).

**Some words are keywords only in one place**, and ordinary names everywhere else:

| Word | Is a keyword | § |
|---|---|---|
| `view` | before `struct`, `type`, a type parameter, and `fn` in a type | §6.7, §7.8 |
| `ref` | before a type parameter | §22.8 |
| `type` | as a member: an associated type | §8.5 |
| `default` | as an arm of a `switch` | §10.3 |
| `into` | before `@` after a parameter's type | §6.7 |
| `to` | in a `sends` pair | §6.7 |
| `per` | in a pack's type, `..usize per A` | §8.7 |
| `on` | before an event's name, where a declaration may begin | §3.1 |
| `events` | before `<`, where a declaration may begin, and as what a type parameter must have | §3.1 |
| `syntax`, `pattern`, `expand` | in a `macro`'s body | §12.1 |

**Reserved for future use:** `async`, `await`, `where`, `yield`, `comptime`, `collect`
(§9.9), `try` and `final`. A reserved word used as a name is an error (DZ0206). (D-0166)

**Reserved because other languages use them:** `match`, `catch` and `throw`. Dazzle writes
`switch` for `match` (§10.3) and has no exceptions (§9), so these are answered with what Dazzle
writes instead, and are never names either. (D-0166)
