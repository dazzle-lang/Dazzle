---
id: D-0138
title: A reference or nothing is (&T)?, and ^T is C's
status: decided
revises: D-0015, D-0050, D-0081, D-0083, D-0093, D-0098, D-0100
---

**Decided: row 1 of [T-0305](../tasks/T-0305-six-spellings-that-do-two-jobs.md), changed**
(r179, 2026-11-30, by the user; built in [T-0323](../tasks/T-0323-safe-element-or-nothing-t-t.md)).
What a safe lookup hands back, "an element, or nothing", is spelt `(&T)?` (`(&mut T)?`),
chosen over `?&T`: an optional like any other, empty when it is `none`, taken apart with `or`
and `if let`, compared with `none`. Text and a slice that may be absent follow, also the
user's call: `(&str)?` and `(&[]T)?`, where they were `^str` and `^[]T`. `^T` is C's
pointer, read only in `unsafe` or turned into a reference where its tie is known; `^cstr` is
C's text. Revises D-0093 (r90's "an optional view is a pointer", r97's `T::Item?` as `^T`).
Spec: §5.3, §5.6, §6.7, §9.1, §9.3, §13, §14.4.

**Why.** `^T` was both C's pointer, read only in `unsafe`, and the safe result of `get`,
`first` and every map lookup, tied by `in`; the type did not say which, absence was `null`
for one and `none` for every other optional, and `map.get(k) or 0` was refused for an `i32`
map. It was the one place where a type hid whether code was safe.

**What it decides.**

1. `(&T)?` is a type, an optional of a reference, which only safe code makes: from a `&T`, as
   any value becomes an optional, or from a safe call. Turning it back into a reference with
   `or` or `if let` needs no `unsafe`. In C++ it is one pointer, as `^T` was.
2. `if let &v = xs.get(i)` binds the `&T` it holds, as it did for `^T`, and so does `if let v`;
   `&mut v` binds the `&mut T` of a `(&mut T)?` and is refused for a `(&T)?`.
3. `null` where a `(&T)?`, `(&str)?` or `(&[]T)?` is wanted, or compared with one, is an
   error whose fix writes `none`. A lookup's result given where `^T` is written is a type
   mismatch whose help says what to write. `^str` and `^[]T` are `DZ0575` and `DZ0577`, which
   `dz fix` respells. `DZ0576` (`(&T)?` refused) is retired.
4. A generic `T::Item?` whose instance is a reference is the same `(&T)?`.
5. `(^T)?` is not a type: a pointer already says it may be absent.

**Not changed:** a safe function may still return a tied `^T` (`^mut u8 in self` from an
allocator, a context's pointer field): those really are pointers, and a blanket rule would
refuse them.
