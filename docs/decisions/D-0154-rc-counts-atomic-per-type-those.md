---
id: D-0154
title: Rc counts atomic per type: those parallel code reaches
status: decided
---

**Decided, 2026-12-06, by the user: spec §22.4.** Built in
[T-0278](../tasks/T-0278-rc-counts-atomic-per-type-or.md). The user's choice was to measure
first and make counts atomic per type if the cost was real.

**What it replaced.** Since T-0266, every `Rc` and `Weak` in a program with a `parallel`
block, a `parallel for` or `spawn` anywhere counted with atomics. Measured on 2026-12-06, 20000
sprites sharing 8 `Rc<Texture>`s, 200 frames, in a program whose only parallel code is a
`parallel for` over a list of `i32`:

| Loop | Plain counts | Atomic counts |
|---|---:|---:|
| Reading through each sprite's texture (`if let`, no count taken, T-0002) | 1.40 ms | 1.47 ms |
| Cloning each sprite's texture into a batch, and dropping the batch | 4.43 ms | 20.6 ms |

clang; gcc the same within 0.3 ms. A count up and down per handle costs 4.6 times as much
atomic, for textures no other thread ever touched.

**The rule.** An `Rc<T>`'s counts are atomic when code running at the same time may reach a
`T`'s value, and plain integers otherwise. What a `parallel` block's calls or a `parallel
for`'s passes reach: the types of what they read and are given, through fields, type
arguments, an `Rc`'s own value (a pass that reaches an `Rc<Scene>` may clone the scene's
`Rc<Mesh>`), and the structs that inherit a polymorphic one. An `Rc<Button>` and an
`Rc<UiElement>` share one count, so if either is reached both are atomic. A generic body
whose parallel code reaches a type parameter makes every count atomic. `spawn` adds nothing,
since what it is given holds no `Rc`.

**Why per type, and not per field or per local.** Per field, an `Rc` and an atomic `Arc`
underneath chosen by the compiler, was the user's own first idea: `Sprite.texture` atomic,
`Cache.textures` plain. It needs two C types for one Dazzle type, a conversion at every
assignment between them, and functions compiled twice. A type's count is one function per
instance, so per type needs none of that. Per field stays out until a program shows one type
being atomic everywhere costs something.

**Why `std`'s, not a builtin for every program.** The answer depends on the whole program,
so a library that branched on it could behave differently in each program that uses it.
`std`'s counts change only speed. `counted_across_threads(T)` is a builtin only `std` may
call, as `dyn_sizeof` is.
