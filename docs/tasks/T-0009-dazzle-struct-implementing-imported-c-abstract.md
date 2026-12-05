---
id: T-0009
title: A Dazzle struct implementing an imported C++ abstract class
milestone: M7b
status: done
kind: design
area: interop
where: `crates/dz_check/src/lib.rs` (`collect_base`, DZ0541); `crates/dz_c/src/wrap.rs`; `crates/dz/src/wrap.rs`
---

**Decided against, 2026-12-05 (D-0148, r201).** A Dazzle struct does not inherit a C++
class. A library's virtual functions are implemented in C++ the program writes, which
forwards each to a Dazzle function, and DZ0541's help writes that class to start from: the
importer keeps one per class with virtual functions, `Header::forwarders`. The Jolt example's
contact listener is written so (`examples/jolt/vendor/layers`). What follows is the plan as
it stood, kept as the record of what was weighed. Where a library calls a forwarded
function from its own threads is T-0366.


**Rewritten 2026-12-05** for the C output. The October plan let C++ build the vtable "since
Dazzle emits C++". It does not any more (D-0145), so `dz` has to write the C++ subclass
itself, among the wrappers (D-0146).

**What is missing.** Probed 2026-12-05:

```cpp
class Listener {
public:
    virtual ~Listener() = default;
    virtual void on_event(int code) = 0;
};
void fire(Listener& l, int code);
```

```dz
struct Printer : pr::Listener {      // DZ0541: imported from C++, cannot be a base yet
    pub seen: i32 = 0
}
```

Jolt cannot be used without this. `ContactListener`, `BroadPhaseLayerInterface`,
`ObjectVsBroadPhaseLayerFilter` and `ObjectLayerPairFilter` are abstract classes a program
must implement, and there is no function-pointer alternative. A C library's callback is a
function pointer, and that already works (`apply(int (*)(int), int)` takes a Dazzle `fn`).
A C++ library's callback is usually a virtual method, and that is this task.

**How it would work.** For each Dazzle struct that names an imported abstract class as its
base, `dz` writes a C++ class among the wrappers:

```cpp
struct dz_impl_game_Printer final : pr::Listener {
    void* self;                                       // the Dazzle object
    void on_event(int code) override { game__Printer__on_event(self, code); }
};
extern "C" pr::Listener* dz_impl_game_Printer_new(void* self) { return new dz_impl_game_Printer{ {}, self }; }
extern "C" void dz_impl_game_Printer_delete(pr::Listener* p) { delete p; }
```

`game__Printer__on_event` is the C output's own function for the Dazzle method, declared
`extern "C"` here. The C++ object is the one C++ holds. The Dazzle struct owns it, and its
drop deletes it. Passing `&mut p` where a `pr::Listener&` is wanted passes that object.
T-0018's inheritance supplies the base's other methods.

**Decisions for the user**, each to record:

1. **The syntax**: `struct Printer : pr::Listener`, Dazzle's own inheritance (r30), which
   the probe tried; or `impl pr::Listener for Printer`, as if the abstract class were a
   trait. The first matches C++ and Dazzle's inheritance. The second matches what the
   check is: every pure virtual is a required method, as a trait's are, and its error
   should read like the trait's.
2. **Which methods**: only pure virtuals must be written. An overridable virtual with a
   body may be written, and calls C++'s when it is not. That means a second forwarder
   per virtual.
3. **Lifetime at the boundary.** `physics.SetContactListener(&listener)` keeps the
   pointer across frames. §15.2 makes that call `unsafe` unless the recipe's `keeps`
   vouches for it, which is the rule for any pointer C keeps. So the programmer keeps the
   listener alive, and the drop is the only safe way to free the C++ object. This should be
   said in the spec, not fallen into.
4. **Threads.** Jolt calls listeners from its job threads. A forwarder calling Dazzle on
   another thread means the struct must be `Share` and its method may not be
   `#[main_thread]` (§22). The check should require it where the recipe says the library
   calls back from threads.

## Where the code is

| What | Where |
|---|---|
| An imported base refused | `collect_base` in `crates/dz_check/src/lib.rs`, "is imported from C++, and cannot be a base yet" |
| The wrappers written and compiled | `crates/dz_c/src/wrap.rs` (`units`); `crates/dz/src/wrap.rs` |
| A Dazzle method's C name | `impl_fn_name` in `crates/dz_c/src/lib.rs` |
| Inheritance of imported classes | T-0018 |

**Done when** the user has decided the four points. Then `tests/run/cppinterop` implements
an abstract class with two pure virtuals and one virtual with a body, and passes it to a
C++ function that calls each. A struct missing a pure virtual gets the trait-like error.
T-0010's Jolt proof then uses a real `ContactListener`.
