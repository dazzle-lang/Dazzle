---
id: T-0811
title: A default given to an optional field is lost
milestone: M8
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-28](../audit-2026-12-22.md#aud-28): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lift.rs`, about line 48
- `crates/dz_c/src/lower.rs`, about line 8084

**Done** (2026-12-22): A field's, a payload's and a parameter's default, a constant (an associated one too) and a static are converted to their declared type as a `let` is: a `T` to its `T?`, a `Box<Square>` to a `Box<Shape>`. The value's own function hands back the declared type (`lift::converts`, which was `makes_slice` alone, for slices), and a parameter's default is converted where it is given (`default_arg`). In most places what was written did not build: the C compiler refused it.

Found on the way: a tuple with an optional part, `let p: (i32?, u8) = (6, 7)`, did not build anywhere, a plain `let` included. A tuple literal now makes the tuple wanted, and a whole tuple is converted part by part. The same for a whole array is T-0920.

`tests/run/optional_defaults` has each kind of default. The C of `optional_index`, `reflect` and `small_conveniences` is the only C of `tests/run` that T-0810 to T-0813 changed, and it is clean under AddressSanitizer and UBSan.
