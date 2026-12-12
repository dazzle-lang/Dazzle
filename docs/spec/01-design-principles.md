# 1. Design principles

Dazzle answers a specific complaint. C++ gives you control and abstraction, but buries them
under forty years of syntax and undefined behaviour. Odin gives you clarity, but takes away
encapsulation, RAII, and the layered abstractions a large codebase needs.

The principles, in priority order. When two conflict, the earlier one wins.

1. **You can always see the machine.** No hidden control flow, no garbage collector, no
   runtime you did not ask for. You can always see where a line's memory comes from: the
   compiler places each value in a region, an arena or on the heap (§14.6), the editor shows
   it on hover and `dz placements` for a whole program, and what is freed is freed at a
   known point (§6).
2. **Destruction is deterministic and automatic.** RAII, with three special members instead
   of C++'s five-and-a-half: a constructor, `clone`, and `drop` (§6).
3. **Encapsulation is enforced, not conventional.** Private is the default (§4). The
   compiler, not a naming convention, stops layer N+1 from reaching into layer N's guts.
4. **Errors point at your code.** Generics are checked at their definition (§8.1), Dazzle
   monomorphizes them itself (§8.4), and the output maps back to the source with `#line`
   (§16.3). Together these report a mistake in a generic function in *that function*, not in
   a 400-line instantiation trace.
5. **The escape hatch is a door, not a hole.** C interop is a first-class feature with a
   real header importer, not hand-written declarations (§15). Raylib, SDL, Box2D, and any
   library with a C API work on day one. The door is C's, not C++'s: a C++ library is reached
   through C wrappers `dz` writes (§15.6), because Dazzle code living under C++'s rules would
   have no ties and no placement there (D-0145).
6. **Compile fast.** Someone working in a large native codebase recompiles hundreds of
   times a day, so a design that trades compile time for cleverness loses. This is why
   Dazzle compiles to C, which a fast C compiler such as TCC builds while you work, and not
   to C++; a Cranelift backend with a JIT is planned beside it (§16, D-0145).

## 1.1 Non-goals

- **Memory safety by refusing aliasing.** Dazzle is not Rust, but it makes Rust's promise:
  **a program with no `unsafe` has no undefined behaviour**, on one thread and across
  threads, data races included. No read or write of freed memory, no payload used under
  another variant, no memory written while another thread reads it, nothing C leaves
  undefined.

  It keeps the promise without Rust's rule that memory is either shared or changed, never
  both. On one thread memory may be both, which game code leans on. What it may not be is
  freed, or given another variant, while something else can still see it. Code that runs at
  the same time is held to the stricter rule: only one of them may write a place.

  Each part of the promise is a rule of the language:
  - a value used after a move is an error, and no value is dropped twice (§6.4);
  - a reference used after a call killed the memory it points into is an error, and a
    call reaches what it kills through one argument only (ties, §6.7);
  - reading or writing through a raw pointer, and turning an untied one into a reference,
    happen only inside `unsafe` (§5.2);
  - every value is initialised (§6.2), every index is checked in every build (§5.3),
    arithmetic is defined (§5.1, §10.6), `or unreachable` panics (§9.4), and a loop runs
    as written, even one with no side effects that never ends (§16.5);
  - running out of stack is a panic (§9.8), not a write into whatever lies past the stack's
    end. A frame larger than the guard page is touched a page at a time wherever the C
    compiler can (GCC and clang on Linux, MSVC always; TCC and Apple's clang cannot), so its
    first write past the end faults rather than lands in other memory;
  - a static is checked as a parameter is, and dropped at exit in an order a drop can rely
    on (§7.7);
  - a C or C++ function that can be handed a pointer is vouched for in its library's
    recipe, and one that keeps the pointer is `unsafe` to call (§15.1, §15.2);
  - code that runs at the same time, a `parallel for`, a `parallel` block or a thread of
    its own, writes only what no other code running then touches, and shares only what is
    `Share`, checked at compile time. A static, or C that is not thread-safe, is reached
    from the main thread only (§22).

  A leak is not part of the promise, as it is not of Rust's. A cycle of `Rc`s is never
  dropped: that wastes memory, but reads none that was freed. A debug build names one
  (§14.5, D-0122).

  The promise ends where these rules do, and that is where to look for a bug:
  - **`unsafe`**, a block or an `unsafe fn`'s body, which vouches for what it does;
  - **`std`'s trusted bodies**: its containers' `kills` clauses are written by hand over
    `unsafe` code, and checked at run time in debug builds (§6.7, §14.2);
  - **the C and C++ a program calls**, the `keeps` list a recipe vouches for (§15.1), and a
    recipe's word that a C function is thread-safe (§22.5);
  - **`std`'s hand-written `Send` and `Share`**, on `Mutex<T>`, the atomics, `Once<T>`
    and channels, which synchronise in `unsafe` code (§22.2);
  - **a frame larger than the stack's guard page** built by a C compiler that cannot touch
    it a page at a time (TCC, Apple's clang): its first write may land past the stack's
    end rather than fault.

  See D-0094.
- **A garbage collector, green threads, or any implicit runtime.**
- **Source compatibility with C++, or calling it directly.** Dazzle calls C. A C++ header is
  reached through `extern "C"` wrappers `dz` writes over it (§15.6; D-0145, D-0146).
- **Being small.** Odin is small, and that is the problem being solved here.
