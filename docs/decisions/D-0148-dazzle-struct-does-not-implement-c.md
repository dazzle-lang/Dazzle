---
id: D-0148
title: A Dazzle struct does not implement a C++ class
status: decided
---

**Decided, 2026-12-05, by the user: spec §15.6, r201.** Settles
[T-0009](../tasks/T-0009-dazzle-struct-implementing-imported-c-abstract.md), against it.

**The question.** A C++ library's callbacks are usually virtual functions: Jolt's
`ContactListener` and its three layer filters are classes a program derives from. Should a
Dazzle struct be able to name an imported C++ class as its base, `struct Printer :
pr::Listener`, with `dz` writing the C++ subclass that forwards each virtual function to the
Dazzle method? T-0009 laid that out: a generated class among the wrappers, the Dazzle struct
owning the C++ object, and four further questions: the syntax, which virtuals must be
written, the lifetime of an object the library keeps, and the threads it is called on.

**Decided: no.** A Dazzle struct inherits only a Dazzle struct (§7.3). A library's virtual
functions are implemented in C++ the program writes, in a file the recipe's `sources`
build, which forwards each to a Dazzle function through a function pointer and the state
the program gives it. `examples/jolt/vendor/layers` does this for Jolt's filters and its
contact listener.

The error that refuses `struct Printer : pr::Listener` (DZ0541) writes that class to start
from: every virtual function of the class and its bases, each forwarding to a function
pointer that takes the object's `state` first.

```cpp
class DzListener final : public pr::Listener {
public:
    void* state = nullptr;
    void (*on_event_fn)(void* state, int) = nullptr;
    void on_event(int code) override { return on_event_fn(state, code); }
};
```

**Why.** The user's call, on Claude's reasoning:

- **It would bring C++'s object model into Dazzle**: vtables, a base Dazzle does not own,
  and a generated subclass whose identity is a C++ object. Dazzle keeps RAII to three
  special members and enforces its own encapsulation, and a struct that is really a C++
  object breaks both.
- **What is hard does not go away.** The library keeps the object across frames, and Jolt
  calls it from its job threads: T-0009's points 3 and 4. Behind generated code those look
  safe when they are not. Written in C++ by the program, what the library keeps and where it
  calls are where a reader looks for them.
- **The way through already works.** A C function pointer takes a Dazzle function, so the
  forwarder needs nothing new, and it is how §15.6 already handles C++'s standard library:
  what does not cross goes through a little C++ of the program's own.

**What it changes.** §15.6 says so beside the shim. T-0009 is closed, and T-0010's Jolt
example uses a contact listener written this way. Where a library calls the forwarded
function from its own threads is T-0366's question, as it is for any callback.
