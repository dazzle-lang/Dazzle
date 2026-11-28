---
id: D-0124
title: One query for any number of types: a reference implements a receiverless trait, and repetition over types
status: decided
---

**Decided, 2026-11-28, r164: spec §7.6, §8.7, §22.8.** The user's calls, over one session.
It amends [D-0096](D-0096-threads-safe-multithreading-built-on-ties.md)'s query.

**The question.** How a query of an ECS keyed by type is written, so that a system says what
it reads and writes, and two systems that do not interfere run side by side.

**Decided.**

- The ECS is a library. `std` gains nothing but what it already had: "the ECS is just an
  example to show that the language is capable of it".
- **One `Query` over a pack**, never `Query2`, `Query3`: "use a single query function
  instead of one per each argument size".
- Spelled `world.query<&mut Position, &Velocity>()`, D-0096's spelling. A bare `Position`
  or `mut Velocity` was considered and dropped.
- The language changes that need it: `&T` and `&mut T` implement a trait whose functions
  take no `self`; a pattern repeats over a pack's types alone; a tie repeats over them.

**Rejected on the way.**

- `std` holding the ECS core, so its `Query` could be `unsafe impl Send`.
- Any library vouching `Send` under `unsafe`.
- A tied raw pointer crossing threads as a reference does: a query holding `^mut` sets could
  write through them whatever was asked, so two systems could never read one component.
- `Read<T>`/`Write<T>` as what a system or a caller writes. The library uses them inside.

**What changed from D-0096.** No raw pointer and no `unsafe` in the query: each component is
a `&` or a `&mut`, so §22.2 needs no exception. So D-0096's "`join` reads access off the
types" became reading it off what the view holds, which is sound where a type argument
was only a promise. Implementations on reference types, which D-0096 avoided needing, are
allowed for traits with no `self`, where a method call can never be ambiguous. `ref`
parameters, which D-0096 introduced for this, are built and not used by it.
