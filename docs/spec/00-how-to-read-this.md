# 0. How to read this document

This specification is the contract the compiler is built against: where the two disagree,
the compiler is wrong. Each change to the language is a revision row in §21.

Each rule is stated as the language has it. A rule that settled a question cites the
decision, `(D-0094)`: that file in `docs/decisions/` (§18) records the question and why it
was settled so. Questions still open are kept there, with `status: open`, or as tasks in
`docs/tasks/`, and are not marked in the text.

Every code sample is a valid Dazzle program, or a statement or declaration of one, unless it
is marked invalid. A line that is an error says so in an `// error[DZ0401]: why` comment,
with the diagnostic code the compiler gives there; nothing else in that sample is an error. A
program followed by a `text output` block prints exactly that. The compiler's tests hold every
such claim to what the compiler does. `dz explain DZ0401` prints what a code means, with a
wrong and a right program.

Sections cite one another as `§6.4`. The numbers never change, so code, commits and other
documents cite them too.

## 0.1 The whole language on one page

If you read nothing else, read this. Everything after it is detail.

```dz
// no imports: dazzle.toml names what every file can use — `std`, `engine`, `rl` (§3.2)

pub struct Buffer<T> {                // private by default; pub / pub(module) / (nothing)
    m_items: List<T>                  // owns memory -> Buffer moves; `.clone()` copies it
    m_pushes: u32                     // fields default-initialise; no uninitialised memory
    tie @items = m_items@items        // a public name for the memory it owns (§6.7)

    pub Buffer(cap: usize) { m_items.reserve(cap) }   // constructor; no allocator anywhere

    pub fn length(&self) -> usize { return m_items.len() }          // &self     = reads
    pub fn push(&mut self, v: T) kills self@items sends v to self { // &mut self = mutates
        m_items.push(v)
        m_pushes += 1
    }
}

impl<T> Drop for Buffer<T> {                    // destructor -> runs deterministically at scope end
    fn drop(&mut self) { println!("{} pushes", m_pushes) }
}

impl<T: Clone> Clone for Buffer<T> {            // copy constructor -> `b.clone()` when T is
    fn clone(&mut self, other: &Self) { m_items = other.m_items.clone() }
}
```

| Concept | Syntax | One-line rule |
|---|---|---|
| Refer to a value | `&T` `&mut T` `^T` `^mut T` `own ^mut T` | `&`/`&mut` are non-null and **stack-only**; nothing reachable through a `&` is written; `^` is a C pointer, read-only unless `^mut`; `own ^` means you free it; `^T` → `&T` needs an `or` clause, `&T` → `^T` is free, and reading or writing *through* a pointer is `unsafe` (§5.2) |
| Move vs copy | `let b = a` / `let b = a.clone()` | a value that owns anything moves when it is used by value, and is copied only by `.clone()`; plain data copies (§6.3, §6.4) |
| Invalidation | `fn push(&mut self, v: T) kills self@items` | every function says which ties (`@items`) it may end; a reference into a killed tie is an error to use; aliasing stays legal (§6.7) |
| Memory | `List<T>()` | a program names no allocator: the compiler places each value — the scope's region, the caller's result, else the heap; `#[no_heap]` refuses the heap in a function and what it calls (§14.6) |
| Homes | `fn push(&mut self, v: T) sends v to self` / `fn pop(&mut self) -> T? in self@home` | a value's memory stays where it was placed, its home; a function says where it hands what its inputs own (`sends`) and which input's home an owned result is in (`in x@home`), and callers place by it (§6.4, §6.7) |
| Absence | `T?` | postfix, binds to the type name. `^T?` is a pointer to an optional; an optional pointer is just `^T` (§9) |
| Failure | `fn f(…) !-> T` | `!` marks the *signature*, never a type: there is no `T!` to store, annotate or point at. A function type is a signature, so it may: `fn(&str) !-> i32` (§9) |
| Handle anything fallible | `let v = f() or { e -> … }` | one clause for a call that may fail, a `T?` and a `^T` alike (§9.4) |
| Propagate | `f() or return` | only where the enclosing signature can carry the failure |
| Fall back | `f() or Textures::Missing` | "on failure use this instead" — the common case in game code |
| Sum type | `union S { A{…} B{} C }` + `switch` | tagged, exhaustive, no fallthrough; bare `C` carries `struct C` (§7.5) |
| Interface | `trait X` + `impl X for Y` | bound `<T: X>` = static dispatch; `^X` = fat pointer, so the object stays the same size; an `impl` lives with the trait or with the type, so a module can add a trait to a type it did not write (§7.6) |
| Generics | `fn f<T: Ord>(…)` | checked once at the definition, then monomorphized by Dazzle (§8) |
| Packs | `fn call<..A>(f: fn(..A), args: ..A) { f(..args) }` | any number of types, as C++'s `Ts...`; the body sees a tuple, `..t` spreads one, `..g(args)` repeats a pattern per element, `countof(A)` counts them (§8.7) |
| Closures | `xs.sort_by(fn(a, b) { return a.hp < b.hp })` | a function without a name; captures what it uses by reference, worked out from use; a view, never stored (§7.8) |
| Threads | `parallel for &mut e in xs { … }`, `parallel for &e in xs into all { … }`, `parallel { a(…) b(…) }` | passes and calls run at once, and `into` gathers what the passes make; what one writes no other touches, checked at compile time; `Send`/`Share` say what crosses; statics and C are `#[main_thread]`; a function that gives a parameter to a block says `lends` (§22) |
| Module | one `dazzle.toml` = one module | folders mean nothing; a dependency's key is the name every file writes, `rl::DrawLine`, and `open = true` writes its exports bare (§3) |
| Metaprogramming | `macro m -> decl { … }`, invoked `#m …`; an `expr` or `stmt` macro `m!(…)` | declarative pattern → expand, so the LSP can complete inside it (§12) |
| Reflection | `typeof<T>()` | one static table; your structs carry zero extra bytes (§13) |
| Compiles to | Machine code by Cranelift inside `dz` for a debug build, and C, built by any C compiler (clang, GCC, MSVC, TCC), for a release one | with `#line` back to `.dz`, so debuggers and profilers show your source; C headers are imported and called directly, C++ ones through `extern "C"` wrappers `dz` writes (§15.6); what each backend is for is in §16 (D-0145, D-0285) |

**The five rules that shape everything else:** private by default · no implicit numeric
conversions · every value is initialised · moved-from values reset, running no code · a
reference lives only where references live — a local, a parameter, a result, or a view
struct — never in an ordinary field or a container (this is why no struct carries a
lifetime, and ties, §6.7, are enough).

**And the promise they add up to:** a program with no `unsafe` has no undefined behaviour
(§1.1), on one thread and across threads, data races included (§22).
