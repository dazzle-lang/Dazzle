---
id: T-0571
title: An unsuffixed integer literal too big for `i32` is accepted and wraps
milestone: none
status: done
kind: bug
area: checker
---

Spec §2.5 says a literal that does not fit the type it is given is an error, and it is
(`DZ0502`) when the type is written. With no type written, the literal takes `i32` and wraps
silently:

```dz
fn main() {
    let d = 3000000000
    println!("{}", d)            // prints -1294967296
    let h = 0xDEAD_BEEF          // accepted
}
```

## What was done (2026-12-12)

A literal's range was checked against the type its context gave it, and the default given
where nothing did, `i32`, was given in `BodyBuilder::finish` with no check at all. It cannot
be checked where the literal is: since T-0475 a later use may still type it, and the body is
checked again with that type. So once a body is finished, `untyped_past_default` lists the
literals still untyped whose value does not fit an `i32`, and each is DZ0502 with a help
naming a suffix or a type on the binding. Only the last pass's diagnostics are kept, so a
literal a use typed is not reported. `-2147483648` is one literal, a negation of one, and fits.

Two exceptions, each for a reason:

- **A literal `as` converts keeps its value**: `18446744073709551615 as u64` is that number, as
  T-0391 built and `hazards_arith` runs. §2.5 does not say so, and §10.6's `300 as i8` reads
  as an `i32` converted; **for the user**: whether §2.5 should say that `as` gives a literal its
  whole value, which is what the compiler does.
- **A literal another error is about already** gets no second one, as in `fn() { return
  5000000000 }`, where nothing is returned (invariant 6).

No example, run program or bench program had such a literal. `tests/errors/literal_past_its_default.dz`
has the refused forms and the accepted ones; `typeerrors` and `typed` a case each.

| Where | |
|---|---|
| `crates/dz_check/src/build.rs` | `untyped_past_default`; `finish`, where the default is given |
| `crates/dz_check/src/check.rs` | `report_untyped_past_default`, called from a body's `finish` and a closure's |
| `crates/dz_check/src/check.rs` | `function_body`: the passes T-0475 checks a body in |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
