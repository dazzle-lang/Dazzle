---
id: D-0146
title: C++ libraries are imported through generated C wrappers
status: decided
revises: D-0145
---

**Decided, 2026-12-05, by the user: D-0145's option 2, spec §15, r188.** Built in
[T-0352](../tasks/T-0352-c-libraries-through-generated-c-wrapper.md).

**Decided.** Dazzle's output stays C and its foreign interface the C ABI (D-0145), but a C++
header is importable again: `dz` writes an `extern "C"` wrapper over each of its functions,
methods, constructors and destructors, compiles them with the C compiler's C++ mode, and the
C output calls the wrappers. D-0145 had not taken this option. The user changed it on
2026-12-05, when deleting the C++ backend would have left `examples/sdl3`'s Dear ImGui panel
and `tests/run/cppinterop` to be skipped. The user's reason was that a tool binding C++
automatically was coming anyway, so it was better built now than projects turned off.

The user's answers on the design:

- **The whole header is wrapped**, not only what a program calls. Wrappers are compiled
  once, up front, and kept in the per-user cache. Calling a function the program never
  called before, such as `ImGui::Button` in a new project, then compiles nothing. Wrapping
  only what was called would compile something on every such edit.
  **Amended 2026-12-22 by the user (T-0782, T-0921, r336):** they are kept in the project's
  `build/`, as the library is, and each project compiles its own.
- **A class is a C struct of the same layout**: the same size and alignment, its public
  fields at their offsets, and the rest padding. So a class is still a value in Dazzle, a
  field of a struct or an element of a `List`, and its fields are read without a call. A
  class C cannot move by its bytes, one with a move constructor that is code, is instead a
  pointer to a C++ object on the heap. That is a matter for the compiler, not the program.
  **Amended 2026-12-05 by the user (T-0377, r221):** a class is moved as its bytes only
  when C++ says it is trivially copyable; any other is kept on the heap and moved as the
  pointer, and a constructor's result is built in place. A user copy constructor (a class
  that keeps its own address) and copy and move constructors that are all deleted (one C++
  never moves) had slipped through "a move constructor that is code".
- **`#[export]` means what `#[export(c)]` does**: an `extern "C"` function with no
  mangling. Exporting to C++ goes, since there is no C++ output to put it in. Neither is
  built yet (§15.5).
- **The proof is `examples/sdl3`'s ImGui panel**, built through C and used interactively.

**What changes for a program.** Only one thing does. A C++ class with a destructor, or
since T-0377 any class kept on the heap, is move-only in Dazzle even when it has a copy
constructor. Through C, copying it would copy
its bytes, and the destructor would then run on the same resource twice. Calling the copy
constructor through a wrapper on every copy would make `=` a call. Before r188, such a
class was an ordinary value. `clone()` through the copy constructor would be the way back,
and is not built (T-0352's limits). Everything else of §15.2–§15.4 imports as it did:
overloads, default arguments, constructors, templates named in `[cpp.instantiate]`,
namespaces and printf's kind of variadic.
