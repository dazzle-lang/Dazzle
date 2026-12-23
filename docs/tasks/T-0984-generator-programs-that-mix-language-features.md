---
id: T-0984
title: A generator of programs that mix the language's features
milestone: M22
status: done
kind: feature
area: testing
filed: 2026-12-23
---

Two audits by hand, 88 findings and then 47, found most of theirs where two or three ordinary
features meet, and the tests take the features one at a time. `tools/fuzz_mix.py` writes such
meetings at random and runs each program on every C compiler there is, and under AddressSanitizer with
regions and without: they must print the same, and every value made must be dropped once.

**Done** (2026-12-23). It is written loosely, and the functions the checker refuses are taken out, so
it also runs what should have been refused. It mixes tuples, arrays, optionals, unions, lists, maps,
`Box`, `Rc`, defaults and named arguments, `or`, `defer`, loops, closures, generics, traits and
`virtual` methods. `--cut` cuts a failing program down to a few lines.

On the compiler as it was before the second audit's fixes, its first 14 functions found four of that
audit's faults (T-0948, T-0951 and two more). After the code generation fixes, 900 functions found three
memory faults of T-0942 and T-0944, which were being fixed, and T-0960. Then T-0985, T-0986 and T-0987,
which neither audit had seen: T-0986 is a crash in one line of ordinary code.

What it does not write yet: threads, `extern` calls, macros, iterators of the program's own, and types of
the program's own that are generic. `docs/testing.md` says how to run it.
