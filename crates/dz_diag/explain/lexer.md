# The lexer, DZ01xx

`dz explain` reads this file: each section is one code, its prose and then a program that
reports the code beside one that does not. The rule itself is the code's doc comment in
`codes.rs`. See `src/explain.rs`.

## DZ0101

Dazzle source is UTF-8, so a file saved as UTF-16 — which some Windows editors still do by
default — is refused before anything else is read. Save it as UTF-8; a UTF-8 byte-order mark
is accepted and skipped.

No example: the mistake is in the file's bytes, not in any text that can be shown here.

## DZ0102

The character is not part of any token: not an operator, not a letter that could begin a
name, not a digit. It is often a typographic character pasted from a document — a curly
quote, a long dash, a non-ASCII symbol.

```dz
on start() {
    let price = 3 € 4
}
```

```dz
on start() {
    let price = 3 * 4
    println!("{}", price)
}
```

## DZ0103

A zero-width space, a joiner or a byte-order mark in the middle of a file looks like
nothing and would make two names that read alike differ. It is refused wherever it is,
outside a string.

```dz
on start() {
    let count​ = 1
    println!("{}", count)
}
```

```dz
on start() {
    let count = 1
    println!("{}", count)
}
```

## DZ0104

A string literal ends at its closing quote, on the same line. A string that runs over
lines is a raw string, written between backticks, or several literals joined.

```dz
on start() {
    let s = "never closed
    println!("{}", s)
}
```

```dz
on start() {
    let s = "closed"
    println!("{}", s)
}
```

## DZ0105

A raw string runs from one backtick to the next, across lines; without the second one it
would swallow the rest of the file.

```dz
on start() {
    println!("{}", 1)
}

const TEXT: &str = `begins and never ends
```

```dz
on start() {
    println!("{}", TEXT)
}

const TEXT: &str = `begins
and ends`
```

## DZ0106

A `/*` comment runs to its matching `*/` — block comments nest, so every `/*` inside needs
its own `*/` too.

```dz
on start() {
    println!("{}", 1)
}

/* a comment that is never closed
```

```dz
on start() {
    println!("{}", 1)
}

/* a comment that is closed */
```

## DZ0107

Only the escapes spec §2.5 lists are recognised: `\n`, `\r`, `\t`, `\0`, `\\`, `\'`, `\"`,
`\x` with two hex digits up to `7F`, and `\u{…}`. A backslash before anything else is a
mistake rather than a literal backslash; write `\\` for one, or use a raw string.

`\x80` to `\xFF` are refused too, as Rust refuses them. In C, C++ or Odin `"\xEE\x83\x97"` is
three bytes, the UTF-8 of U+E0D7; a Dazzle literal holds characters, not bytes, so the
character is written `\u{e0d7}`. The help decodes the run for you.

```dz
on start() {
    println!("\xEE\x83\x97 assets")
}
```

```dz
on start() {
    println!("\u{e0d7} assets")
}
```

```dz
on start() {
    println!("C:\Users")
}
```

```dz
on start() {
    println!("C:\\Users")
}
```

## DZ0108

A number is digits with at most one `.`, an optional exponent and an optional suffix. Two
points, a prefix with no digits after it or letters run into the digits are not a number.

```dz
on start() {
    let version = 1.2.3
}
```

```dz
on start() {
    let version = 1.2
    println!("{}", version)
}
```

## DZ0109

The prefix sets the radix — `0b` binary, `0o` octal, `0x` hex — and every digit must belong
to it.

```dz
on start() {
    let mask = 0b102
}
```

```dz
on start() {
    let mask = 0b101
    println!("{}", mask)
}
```

## DZ0110

A suffix names the literal's type: `i8` to `i64`, `u8` to `u64`, `isize`, `usize`, `f32`
or `f64`. Anything else after the digits is refused.

```dz
on start() {
    let small = 5u7
}
```

```dz
on start() {
    let small = 5u8
    println!("{}", small)
}
```

## DZ0111

A `char` literal holds exactly one character between single quotes. Text is a `str`, in
double quotes.

```dz
on start() {
    let c = 'ab'
}
```

```dz
on start() {
    let c = 'a'
    let s = "ab"
    println!("{} {}", c, s)
}
```

## DZ0112

`_` separates digit groups, so it goes between digits — never last, where it separates
nothing.

```dz
on start() {
    let big = 1_000_
}
```

```dz
on start() {
    let big = 1_000
    println!("{}", big)
}
```

## DZ0113

A warning: an identifier is not in NFC form. A character in it, such as `é`, is written as
more than one code point, `e` and a combining accent, where editors and most input methods
write it as one. Dazzle compares names by their exact code points (spec 2.4), so it is a
different name from the one written the usual way, and a use spelled the other way does not
find it. `dz fix` writes it in NFC form.

The wrong program writes each `é` as `e` and U+0301; the right one writes it as U+00E9.

```dz
on start() {
    let café = 1
    println!("{}", café)
}
```

```dz
on start() {
    let café = 1
    println!("{}", café)
}
```

