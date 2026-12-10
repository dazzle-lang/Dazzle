# 0. How to read this document

This is the language's design, and the contract the compiler is built against: where the
two disagree, the compiler is wrong. Every change to it is a revision row in §21. It is
still meant to be argued with. Three markers appear throughout:

- **`[DECIDED]`** — settled. Implementation may proceed against it.
- **`[PROPOSED]`** — my recommendation, written as if decided so you can judge it in
  context. Reject freely; nothing depends on it yet.
- **`[OPEN]`** — a genuine fork that needs your call. All of them are collected in §18.

Every code sample here is intended to be a valid Dazzle program (or a deliberately invalid
one, marked as such). They double as the compiler's first test corpus.

## 0.1 The whole language on one page

If you read nothing else, read this. Everything after it is detail.

```dz
// no imports: dazzle.toml names what every file can use — `std`, `engine`, `rl` (§3.2)

pub struct Buffer<T> {                // private by default; pub / pub(module) / (nothing)
    m_data: own ^mut T                // own ^mut T  this struct frees it -> Buffer is move-only
    m_len:  u32                       // fields default-initialise; no uninitialised memory
    tie @items = m_data               // a public name for the memory it owns (§6.7)

    pub Buffer(cap: u32) { ... }          // constructor; no allocator: the compiler places memory

    pub fn length(&self) -> u32 { return m_len }                    // &self     = reads
    pub fn resize(&mut self, n: u32) kills self@items { ... }       // &mut self = mutates
}

impl<T> Drop for Buffer<T> {                    // destructor -> runs deterministically at scope end
    fn drop(&mut self) { ... }
}

impl<T: Clone> Clone for Buffer<T> {            // copy constructor -> `b.clone()` when T is
    fn clone(&mut self, other: &Self) { ... }
}
```

| Concept | Syntax | One-line rule |
|---|---|---|
| Refer to a value | `&T` `&mut T` `^T` `^mut T` `own ^mut T` | `&`/`&mut` are non-null and **stack-only**; nothing reachable through a `&` is written; `^` is a C pointer, read-only unless `^mut`; `own ^` means you free it; `^T` → `&T` needs an `or` clause, `&T` → `^T` is free, and reading or writing *through* a pointer is `unsafe` |
| Move vs copy | `let b = a` / `let b = a.clone()` | a value that owns anything moves when it is used by value, and is copied only by `.clone()`; plain data copies (§6.3, §6.4) |
| Invalidation | `fn push(&mut self, v: T) kills self@items` | every function says which ties (`@items`) it may end; a reference into a killed tie is an error to use; aliasing stays legal (§6.7) |
| Memory | `List<T>()` | no allocator in ordinary code: the compiler places each value — the scope's region, the caller's result, else the heap; `#[no_heap]` refuses the heap in a function and what it calls (§14.6) |
| Homes | `fn push(&mut self, v: T) sends v to self` / `fn pop(&mut self) -> T? in self@home` | a value's memory stays where it was placed, its home; a function says where it hands what its inputs own (`sends`) and which input's home an owned result is in (`in x@home`), and callers place by it (§6.4, §6.7) |
| Absence | `T?` | postfix, binds to the type name. `^T?` is a pointer to an optional; an optional pointer is just `^T` |
| Failure | `fn f(…) !-> T` | `!` marks the *signature*, never a type. There is no `T!` to store, annotate, or point at. A function type is a signature, so it may: `fn(&str) !-> i32` |
| Handle anything fallible | `let v = f() or { e -> … }` | one clause for `T!`, `T?`, and `^T` alike |
| Propagate | `f() or return` | only where the enclosing signature can carry the failure |
| Fall back | `f() or Textures::Missing` | "on failure use this instead" — the common case in game code |
| Sum type | `union S { A{…} B{} C }` + `switch` | tagged, exhaustive, no fallthrough; bare `C` carries `struct C` |
| Interface | `trait X` + `impl X for Y` | bound `<T: X>` = static dispatch; `^X` = fat pointer, object stays the same size (`std`'s `^mut Allocator` alone is one word, D-0103); an `impl` lives with the trait or with the type, so a module can add a trait to a type it did not write |
| Generics | `fn f<T: Ord>(…)` | checked once at the definition, then monomorphized by Dazzle |
| Packs | `fn call<..A>(f: fn(..A), args: ..A) { f(..args) }` | any number of types, as C++'s `Ts...`; the body sees a tuple, `..t` spreads one, `..g(args)` repeats a pattern per element, `countof(A)` counts them (§8.7) |
| Closures | `xs.sort_by(fn(a, b) { return a.hp < b.hp })` | a function without a name; captures what it uses by reference, worked out from use; a view, never stored (§7.8) |
| Threads | `parallel for &mut e in xs { … }`, `parallel { a(…) b(…) }` | passes and calls run at once; what one writes no other touches, checked at compile time; `Send`/`Share` say what crosses; statics and C are `#[main_thread]`; a function that gives a parameter to a block says `lends` (§22) |
| Module | one `dazzle.toml` = one module | folders mean nothing; `name = "engine::render"` for nesting |
| Metaprogramming | `macro m -> decl { … }`, invoked `#m …`; an `expr` or `stmt` macro `m!(…)` | declarative pattern → expand, so the LSP can complete inside it |
| Reflection | `typeof<T>()` | one static table; your structs carry zero extra bytes |
| Compiles to | two backends: C, built by any C compiler (clang, GCC, MSVC, TCC), and Cranelift, for faster builds and a JIT (D-0145) | with `#line` back to `.dz`, so debuggers and profilers show your source; C headers are imported and called directly, C++ ones through `extern "C"` wrappers `dz` writes (§15.6). Cranelift is planned (§16) |

**The five rules that shape everything else:** private by default · no implicit numeric
conversions · every value is initialised · moved-from values reset, running no code · a
reference lives only where references live — a local, a parameter, a result, or a view
struct — never in an ordinary field or a container (this is why no struct carries a
lifetime, and ties, §6.7, are enough).

**And the promise they add up to:** a program with no `unsafe` has no undefined behaviour
(§1.1), on one thread and across threads, data races included (§22).
