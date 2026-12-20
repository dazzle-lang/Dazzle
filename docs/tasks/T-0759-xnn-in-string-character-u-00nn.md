---
id: T-0759
title: `\xNN` in a string is the character U+00NN, not the byte NN, and the spec does not say which
milestone: none
status: done
kind: design
area: language
---

Found 2026-12-20 while porting an Odin game editor (project-eve's `dui`) to Dazzle, in a game
over the imgui binding. A design for the user: what `\xNN` means is a spec line.

**What it is.** Odin, C, C++, Go and Python's `bytes` read `"\xEE\x83\x97"` as three bytes:
here the UTF-8 of U+E0D7, a Lucide icon in a font's private-use area. Dazzle reads each
`\xNN` as the *character* U+00NN and stores its UTF-8, so the same literal is six bytes,
`î` `\u{83}` `\u{97}`:

```dz
fn main() {
    let s = "\xEE\x83\x97"   // 6 bytes: 195 174 194 131 194 151
    let t = "\u{e0d7}"       // 3 bytes: 238 131 151, what was meant
    println!("{} {}", s.byte_len, t.byte_len)   // 6 3
}
```

Nothing is reported. The icons were drawn as `î` and two boxes, which only a screenshot
showed. All seventeen icon constants, copied from Odin byte for byte, were wrong.

§2.5 lists `\xNN` "(two hex digits)" among the string escapes and says no more, so the spec
allows either reading. `decode_escapes` (`crates/dz_check/src/lib.rs`) takes the
character's.

**Why it matters.** Text copied from C, C++ or Odin, where `\x` is how a non-ASCII byte is
written, compiles and is wrong. Examples: icon-font code points, UTF-8 sequences in a
protocol, a C header's string constants pasted into Dazzle. Agents porting code meet it
first, since they copy literals as they are. For `\x00` to `\x7F` both readings give the same
byte, so only `\x80` and up differ. A `char` literal, `'\xEE'`, is a character either way,
and U+00EE is the only sensible reading there.

**Why it is this way.** A Dazzle `str` is UTF-8 (`String` is "owned, growable UTF-8 text",
and `from_utf8` checks), so a lone byte `\xEE` cannot sit in one. Taking `\xNN` as a code
point keeps every literal valid text. Rust settles the same conflict by refusing `\x80` and
up in a `str` literal ("out of range hex escape").

**What it would take.** Either way: a spec line in §2.5, a §21 row, and the diagnostic in
`escape` (`crates/dz_lex/src/lexer.rs`). The options:

1. **Refuse `\x80` to `\xFF` in a string literal** (DZ0107), as Rust does.
   - The help decodes the run: "`\xEE\x83\x97` is the UTF-8 of U+E0D7: write `\u{e0d7}`".
     For a run that is not UTF-8, it says a `str` holds only text.
   - `'\xEE'` in a character literal stays U+00EE.
   - Recommended: it breaks only literals that already mean something other than what their
     writer meant, and the help writes the fix.
2. **Take a run of `\xNN` that forms valid UTF-8 as those bytes**, and refuse a run that
   does not.
   - This is C's reading wherever the result is text, and still no lone bytes in a `str`.
   - But `"\xE9"` (Latin-1 `é` to a C programmer, U+00E9 today) is then refused where it now
     works.
3. **Keep U+00NN and say so** in §2.5, with a warning on `\x80` and up pointing at `\u{…}`.
   - The least change.
   - But the literal still means something other than in every language it is copied from.

Whichever is chosen, look in `docs/`, `std` and the examples for `\x80` and up: they may
need changing. Nobody has searched yet.

## Done (2026-12-20)

The user's call: as Rust does. `\x80` to `\xFF` are refused (DZ0107) in a string and in a
character literal alike, since Rust refuses both; `\x00` to `\x7F` are unchanged. The
lexer's `byte_escapes` takes the whole run of `\xNN` that starts at the first such escape and
reports it once, its span the run, and its help decodes it: a run that is UTF-8 names its
characters and writes the `\u{…}` (`\xEE\x83\x97` is U+E0D7, `\u{e0d7}`), a lone byte that
is not says `\u{ee}` is the character U+00EE, and anything else that a string holds text.
The literal is still one token. §2.5, r300, `dz explain DZ0107`, the primer's table and the
tour's text section say so. Nothing in `docs/`, `std`, the examples or the tests used `\x80`
and up. `a_hex_escape_above_7f_is_refused_once_per_run` (`crates/dz_lex/tests/lex.rs`).

## Where the code is

| What | Where |
|---|---|
| the escape and the run's diagnostic | `crates/dz_lex/src/lexer.rs` `escape`, `byte_escapes` |
| what `\x` decodes to, once accepted | `crates/dz_check/src/lib.rs` `decode_escapes` |
