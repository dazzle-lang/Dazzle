---
id: T-0310
title: for c in text is refused for a &str, and a &str has no chars()
milestone: M12
status: done
done: 2026-11-29
kind: bug
area: text
---

Found 2026-11-29 by the roguelike's saved games
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)), reading a map back row by row.

**What it is.** §10.4 lists `for c in text { … }` as iterating "chars of a str". It works
for a `String` and is refused for a `&str`, which is what a line of a file, a parameter and
a literal are:

```dz
fn count(text: &str) -> i32 {
    let mut n = 0
    for c in text {              // DZ0501: `&str` cannot be iterated
        n += 1
    }
    for c in text.chars() {      // DZ0505: `&str` has no field `chars`
        n += 1
    }
    for c in Chars(text) {       // the one spelling that works
        n += 1
    }
    return n
}
```

**Why it matters.** Text that is read is a `&str` far more often than a `String`: every
piece `split`, `lines` and `trim` hand back. `split`, `lines`, `find` and `parse_i64` are
all there on a `&str`, so `chars` missing reads as an oversight, and `DZ0501`'s help does
not name `Chars(text)`.

**Why it is this way.** Not looked into. `String` implements `Iterable` and has `chars()`
as a method of its own; what a `&str` has comes from `std`'s `Text` trait, which seems to
have neither.

**What it would take.** Either the compiler is wrong or §10.4 is, and the spec is the
contract, so: `chars()` on `Text`, and `&str` iterable, in `std` and the checker's `for`.
If the user would rather a `&str` not be iterable, it is §10.4's line that changes, a §21
row, and `DZ0501`'s help should then offer `Chars(text)`. A case in `tests/run/utf8`, which
has `for c in s` over a `String` only.

## Where the code is

| Piece | Location |
|---|---|
| What a `&str` has | `Text` in `crates/dz_project/src/std/text/text.dz` |
| `String`'s `chars()` and `Iterable` | `crates/dz_project/src/std/text/string.dz` |
| What a `for` may walk | the `for` arm of the checker, `crates/dz_check/src/check.rs`, where `DZ0501` "cannot be iterated" is raised |

**Done 2026-11-29.** The compiler was wrong and §10.4 right, so no language change. `chars()` moved from `String` to `Text`, which gives it to a `&str` too, and `&str` implements `Iterable` as `String` does. `tests/run/utf8` walks a `&str` both ways; the roguelike's save reader writes `for c in row`.
