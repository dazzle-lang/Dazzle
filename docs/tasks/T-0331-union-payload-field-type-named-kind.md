---
id: T-0331
title: A union payload field of a type named Kind is the union's tag in C++ (DZ0803)
milestone: M20
status: done
kind: bug
area: codegen
---

**Done 2026-12-01.** Met adding quests to the roguelike (T-0138): `union Goal { Slay {
kind: Kind, wanted: i32 } … }`, where `Kind` is the game's own enum of creatures, was valid
Dazzle and the C++ compiler rejected it (`DZ0803`), on clang++ and g++ alike.

A union's C++ is a struct holding `enum class Kind`, its tag, then a struct per variant for
the payload. Inside it, an unqualified `Kind` is the tag, so the payload's field became the
tag's type: `cannot initialize a member subobject of type 'Goal::Kind' with an lvalue of type
'rogue::Kind'`. Any program type named `Kind` in a payload met it, and so would one named like
a variant's payload struct.

The emitter already wrote every type with its namespace inside a union's methods
(`qualify_all`), for the second reason. It now does for the payload structs too, so the field
is `::dz::rogue::Kind`.

## Where the code is

| Piece | Where |
|---|---|
| The union's C++: the tag, the payload structs, `qualify_all` set around them | `union_decl`, `crates/dz_cpp/src/lib.rs` |
| The test: `Order { Some { kind: Kind, count: i32 } }`, run, on every compiler the suite runs | `tests/run/unions` |
