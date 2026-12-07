---
id: T-0394
title: u32 as char makes a char that is no Unicode scalar value
milestone: M12
status: done
kind: bug
area: language
---

**Decided (the user, 2026-12-05):** option 1: `as char` from an integer is refused, and `char::from_u32(n) -> char?` is added to std. Spec §10.6 says so, with a §21 row and a `dz fix` rewrite if one is certain. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.**

```dz
fn id(x: u32) -> u32 { return x }
fn main() { let mut s = String::from("")
    s.push(id(0xD800) as char)
    s.push(id(0x110000) as char)
    println!("{}", s.byte_len()) }   // 7: the String now holds bytes that are not UTF-8
```

§5.1 says a `char` is a Unicode scalar value, and std code assumes a `String` is UTF-8.
§10.6 does not cover an integer cast to `char`.

**The options.**

1. *Refuse `as char` from an integer*, and give `char::from_u32(n) -> char?`.
2. *`as char` maps an invalid value to U+FFFD*, as reading bad UTF-8 does.
3. *`as char` panics on an invalid value.*

Recommended: 1, as Rust does: a cast that can fail is a call that says so.

## Where the code is

| What | Where |
|---|---|
| Casts checked | `crates/dz_check/src/check.rs`, `cast`; §10.6 |
| `char` | `crates/dz_project/src/std/` |

**Done when** the user has chosen, and the probe is refused, or builds valid UTF-8, or panics, as chosen.
