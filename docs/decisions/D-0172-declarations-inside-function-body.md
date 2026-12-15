---
id: D-0172
title: Declarations inside a function body
status: decided
---

**Decided 2026-12-15, the user's call (T-0667).** A function body may hold declarations, and a
local function may use the enclosing function's variables.

**Why it came up.** §20's grammar had no declaration among a body's statements, but §12.5 says
a `decl` macro "is invoked where a declaration may be, at module level or in a body". The
compiler parsed a declaration in a body and then dropped it without a word: a `struct` or `fn`
written there, by hand or by a macro, was not checked, and its first use was "cannot find"
(DZ0301).

**The rules.**

1. **What a body may declare**: `fn`, `struct` (and `view struct`), `union`, `enum`, `const`,
   `impl` for a type declared in the same block, and whatever a `decl` macro invoked there
   writes. Not `trait`, `macro`, `static`, `extern` or `import`, which are about the module,
   nor an `impl` for any other type; each is an error that says to move it out. A local
   declaration takes no `pub`: nothing outside its block can name it.
2. **Where it is seen**: in the block it is written in and the blocks inside it, from anywhere
   in that block, above its line too, as declaration order never matters in a module (§3). So
   the local functions of a block may call one another, and one may call itself.
3. **Names** follow §7.1's rule for locals: one may shadow a name of the module or of an
   enclosing block, never another of the same block (DZ0306).
4. **A local function may use the enclosing function's locals**, its parameters and `self`.
   What it captures is worked out from use, `&` for a read and `&mut` for a write, and nothing
   is copied, as for a closure (§7.8).
   - **It borrows them at each call, not from where it is written.** A call is checked as if
     what it captures were passed as arguments, and nothing lives between calls: after
     `seen.push(x)`, calling a local function that reads `seen` is fine. This is where it
     differs from a closure, which is made at one point and is ended by a kill of what it
     captured. A call to another local function captures what that one captures as well.
   - **In `parallel`**, a call's captures are checked as its arguments are (§22.7): two calls
     that read a captured local run side by side, two that write one are refused.
   - **It kills nothing it captures** (DZ0438), as a closure does not: a body pushing onto a
     captured list is an error, `total += x` is fine.
   - **Used as a value**, passed as a `view fn`, it is a view of what it captures from that
     point, with §7.8's rules: passed down and called, never stored past what it captures,
     and ended by a kill of a capture.
   - It is called only where every local it captures is declared: a call above the `let` of
     one is an error. One that captures nothing is a plain function, and converts to a
     function pointer as one does.
5. **Local declarations belong to their function's instance.** In a generic function they may
   use its type parameters, `T` in a local `struct Pair { a: T, b: T }`, and there is one per
   instance, as C++ has it. A local function that captures has to be per instance anyway.
6. **A local type's values** go anywhere a value goes: into a `List<Parsed>`, to a generic
   function, returned from a local function. Its name does not, outside its block: the
   enclosing function's own signature cannot name it. Its methods are in its body, as any
   struct's, and an `impl` in the block may implement a trait for it, so a local `Parsed` can
   be printed with `{}` or sorted.
7. **Diagnostics** name it as written, `Parsed`; the C names it after the function and the
   block (`app_main__Parsed`, with a number where two blocks of one function declare the same
   name). A local function becomes a C function taking a pointer to each local it captures,
   so a call costs what any call costs. The editor's outline shows it under its function.

**Where it lands.** The spec (§7, §20's statements, §12.5) and a §21 row are written with the
build, T-0667, so the spec never describes what the compiler refuses: its samples are checked
against the compiler (T-0608).
