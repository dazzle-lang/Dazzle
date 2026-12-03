---
id: T-0350
title: The C build compiles std once per user
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** The third of T-0348's steps toward the C++ build's reuse. The C++ build
compiles `std` once per user and shares its objects between projects (`shared.rs`, T-0182);
the C build compiles `std.c` and `std.inst.c` in every project, and again from clean.

Since T-0348, `std.c` is every non-generic `std` function, whatever the program calls, so
its text depends only on `std` and the build's options, and its object can be shared, keyed
by its text and the compiler's command. `std.inst.c` holds the instances `std`'s own code
needs; whether it depends on nothing in the program as well is to be checked first (an
instance `std` needs at a program's type would go to the program's module, by
`module_order`). TCC (T-0347) is the debug compiler this matters most for: building from
clean should cost a small program next to nothing.

**Done when** a second project's build from clean compiles none of `std`, and a build with
another compiler or options compiles its own.

## Where the code is

| What | Where |
|---|---|
| The C++ build's shared folder | `crates/dz/src/shared.rs` |
| Compiling the C files, an object's key | `crates/dz/src/cbuild.rs` (`build`) |
| Which file an instance goes in | `crates/dz_c/src/lib.rs` (`module_order`, `emit`) |
