# C and C++ interop, DZ07xx

A C or C++ library is vendored as source and described by a recipe in `dazzle.toml`; its
headers are read by libclang into a module of their own (spec §15). These mistakes need a
library, so no single-file program shows them.

## DZ0701

The library's own C or C++ did not compile. It is neither Dazzle's fault nor the Dazzle
code's: the recipe usually lacks a define or an include directory the library needs.

No example: it takes a vendored C or C++ library.

## DZ0702

A header listed in a recipe's `import` could not be read: not found through its include
directories, or with errors of its own that clang reports.

No example: it takes a vendored C or C++ library.

## DZ0703

`import` in a recipe reads headers with libclang, loaded when it is needed; on a machine
without it, nothing can be imported. Install LLVM, or set `LIBCLANG_PATH`.

No example: it depends on the machine, not the program.

## DZ0704

A header that only declares a type — `struct Window;` — gives no size, so a value of it
cannot be made, copied or stored; only a pointer to one can be held (spec §15.2).

No example: it takes a vendored C header.

## DZ0705

A C `union`'s members share one piece of memory, so a literal setting two of them would
keep only the last; set one (spec §15.2).

No example: it takes a vendored C header.

## DZ0706

A bit-field is a few bits inside a larger member, and C++ has no pointer or reference to one.
Copy it into a local, change that, and assign it back (spec §15.2).

No example: it takes a vendored C header.

## DZ0707

An imported struct's array member is a value, except in a packed struct, or inside a member of
one, where it may start at any byte: there it is indexed, iterated or pointed at rather than
taken whole (spec §15.2).

No example: it takes a vendored C header.

## DZ0708

A library whose recipe names its CMake build could not be built: CMake is not installed,
or its configure, build or install step failed. The note holds the end of CMake's output,
which says why; where it names an option the recipe's `options` set, the help says so (spec §15.1).

No example: it takes a vendored CMake project.

## DZ0709

A library with a CMake build has headers only once a build has installed them, and the
editor never runs CMake. Run `dz fetch`, `dz build` or `dz check` once, and its headers can be read
(spec §15.1).

No example: it takes a vendored CMake project.

## DZ0710

A C++ class with a virtual function, a `virtual` base, a constructor of its own, or a
private or protected data member is not an aggregate: C++ makes one only by running a
constructor, which sets its vtable pointer and whatever else the class needs. Nor is a class
built by a literal when a member or base of it is such a class, or has no default
constructor. A literal writes the fields and nothing else, so a virtual call on what it built
would jump through a null pointer, and a private member's initialiser would not run. Call a
constructor instead, `pr::Poly()`; a class that declares none has the default one C++ gives
it, where C++ gives one (spec §15.2).

No example: it takes a vendored C++ header.

## DZ0711

A C++ `const` data member, `const int k;`, is set once, when the object is made, and C++
makes writing it afterwards undefined: the compiler may have kept its value anywhere. So
it is read like any other member, and a literal sets it, as C++'s aggregate initialisation
does, but assigning it or taking `&mut` of it is refused. To change it, build a new value
(spec §15.2).

No example: it takes a vendored C++ header.

## DZ0712

A header can say a pointer parameter is never null: `__attribute__((nonnull))`, naming it or
naming every parameter, or `const char * _Nonnull s`. The function then reads it without
looking, and the compiler that built it may have removed any check it had, so `null` there
is undefined behaviour. Pass a pointer to something; to pass nothing, the function has to
be one that takes a null pointer (spec §15.2).

No example: it takes a vendored C header.

## DZ0713

An `#[export]` function is one C calls, by its own name, declared in the header `dz build`
writes beside the library (spec §15.5). So it is one plain function with a body, neither
generic nor `!->`; its name is free in C and C++; and every type in its signature is one C
has a spelling for: numbers, `bool`, `char`, an enum, `&cstr`, a pointer or a reference to
one of these, a plain `fn(…)`, and a struct of the library's, by value or through a pointer.
A `str`, a slice, an optional, a tuple, a union, a generic type and a closure have none: pass
their parts, or a pointer to a struct that holds them.

```
#[export]
pub fn engine_name(text: &str) -> i32? { … }        // neither type is one C has

#[export]
pub fn engine_name(text: &cstr, out: &mut i32) -> bool { … }
```

No example: only a library, `output = "static-lib"` or `"shared-lib"`, exports functions.
