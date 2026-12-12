---
id: T-0568
title: `or return` in a function returning an optional writes a bare `return;` in C
milestone: none
status: done
kind: bug
area: codegen
---

Undefined behaviour in safe code, which spec §1.1 promises never happens. In a function whose
result is an optional, `or return` on an optional (or a `^T`) is lowered to `return;` with no
value, so the caller reads whatever the result's memory held. Spec §9.5 says the function
returns `none`.

```dz
fn half(n: i32) -> i32? {
    if n % 2 != 0 {
        return none
    }
    return n / 2
}

fn quarter(n: i32) -> i32? {
    let h = half(n) or return
    return half(h)
}

fn main() {
    println!("{}", quarter(3) == none)
    println!("{}", quarter(8) == none)
}
```

With `DZ_CC=gcc`, `dz run` prints gcc's warning, which also breaks invariant 7 (warning-clean C):

```text
main.dz:14:9: warning: 'return' with no value, in function returning non-void [-Wreturn-type]
```

It printed `true` here by luck; with a `(&str)?` result, `q(3) == none` printed `false`. The
warning also points at line 14, the call in `main`, where the `return` is on line 9.

Check every form: `or return` on a `T?`, on a `^T` and on a `!->` call, in a function returning
`U?`, a `(&T)?`, a value and nothing; and add a `tests/run/` program that prints each.

## What was done (2026-12-12)

`or return` is `OrClause::Value` holding a bare `Return(None)`, and `or_failure` lowers it as
any `return`. `return_value` sent a bare one to `finish_return`, which writes `return;` unless
the body is fallible or a constructor. It now returns the optional's `dz_none__…()` when the
body's result is an optional, through `dz_out` when the result is returned that way (an
optional large enough, `Big?` in the test). The checker allows a bare `return` in such a body
only through `or return`, so nothing else meets the new arm.

On this machine gcc 14 and clang 19 no longer warn but refuse the old C
(`-Wreturn-mismatch`), so the program failed to build rather than returning garbage.

`tests/run/or_return` covers every form of §9.5's table that a program can write: a `T?`
and a `^T` into an `i32?`, into a `(&str)? in text` (two words in C) and into a `Big?`
(returned through a pointer), a `T?` and a `^T` into nothing, and `!->` calls into a `!->`
function; each once failing and once not, the same in debug and release, on gcc and clang.

The region snapshot (`what_the_corpus_sends_out_of_a_region_is_pinned`) gains the program's
two heap lines, both rules that were there before: `big(3) == none` compares a `Big?` through
an operator, and `if let b = big(6)` takes one out. Nothing else moved; the fix changes no C
but a bare `return` in an optional's body, which no program built here before.

Left alone: the warning pointed at the wrong line, a `#line` question that no longer arises
here. Found on the way: a literal returned as a `(const &str)?` is refused (T-0611), so the
test's text case uses a `(&str)? in text`.

| Where | |
|---|---|
| `crates/dz_c/src/lower.rs` | `return_value`: a bare `return` in a body whose result is optional returns `none` |
| `crates/dz_c/src/lower.rs` | `or_failure`: an `or` clause's `return`, which `!->` bodies pass on themselves |
| `crates/dz_c/src/types.rs` | where each optional type's `dz_none__…` is written |
| `tests/run/or_return/` | the forms, run |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
