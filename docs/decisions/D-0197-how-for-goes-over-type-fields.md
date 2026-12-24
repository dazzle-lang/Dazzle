---
id: D-0197
title: How `#for` goes over a type's fields
status: decided
---

**Decided by the user, 2026-12-23: as built** (spec §13.6). On 2026-12-06 they had asked for `#for` over
`Self::fields` and `T::fields` (T-0029), written out once for each instance at compile time, mainly so
that a trait's default method can serve every struct in place of a derive, and no step towards running the
program's code at compile time. The spellings and the edges were left open then. They were shown with what
else each could be, which is below, and first of all that the block is checked once.

```dz
trait Serialize {
    fn serialize(&self, w: &mut Writer) {
        #for f: Serialize in Self::fields {
            w.key(f.name())
            self[f].serialize(w)
        }
    }
}

impl Serialize for User {}
```

## 1. What is checked once, and what in each instance

**This one narrows what the user first said**, and they confirmed it. On 2026-12-06 it was "each copy
type-checked". Now: **the block is checked once, where it is written, and each copy is checked only
for what the block could not know.**

- **`f` has a bound, `#for f: Serialize in …`**, and the block may do with a field what the bound says.
  A mistake in the block is one error on its own line, whether or not the function is ever used, as
  §8.1 promises for every generic body.
- **In each instance**, for each field: the type is a struct (`DZ0932`), the field's type meets the
  bound (`DZ0935`), and code there may name the field (`DZ0936`).

An error for one instance reads:

```text
error[DZ0935]: `Plain::b` is of type `f32`, which does not implement `Show`
 8 │         #for f: Show in Self::fields {
   │                 ^^^^ every field's type has to
23 │     pub b: f32
   │         - its type is `f32`
26 │ impl Show for Plain {}
   │      ---- `Plain` takes this default here
```

*Not chosen: no bound, and the whole block checked again for each field*, as C++ and Zig do. It is a
little shorter to write, and lets a block do to an `i32` field what it cannot do to a `String` one, by
testing the type. It costs what §8 was written to avoid: a mistake in a library's trait is found by
whoever first uses it with an unlucky field, once for each, with an error about code they did not
write; the editor can say nothing inside the block; and moves, ties and drops would be worked out again
for every instance. The bound may be left out here, and then a block may do what an unbounded `T` may.

## 2. What the field is called in the block

- **`x[f]` is the field**, a place in any `x` of the type, so one loop reads two values,
  `to[f] = from[f].clone()`. *Others:* `f.value`, which can only mean `self`'s; `x.f`, which looks like
  a field named `f`; `x.$f`, from macros, which this is not.
- **`f.name()` is its name**, as `FieldInfo::name()` is in the run-time table (§13.1). *Other:* `f.name`,
  shorter, but the table has no public fields (D-0128).
- **`f::Type` is its type**, as `T::Item` is an associated type. *Others:* `typeof(f)`, which would be a
  second meaning of `typeof<T>()`; `f` itself, which makes `x[f]` an index by a type.

`f` alone is an error (`DZ0933`).

## 3. Which fields

- **A base's fields too, bases first**, as `fields()` gives them at run time (§13.2) and as they are laid
  out. *Other:* the struct's own only, with the base left to its own `impl`, which would drop them
  without a word when it has none.
- **Private fields, wherever code written in the loop's place could name them** (§4). A default's place is
  the `impl` that takes it, so `impl Serialize for User {}` in `User`'s module goes over all of them. A
  base's private fields are the base's alone, so a struct with such a base has its `impl` written by hand.
- **One it may not name is an error, never skipped** (`DZ0936`). *Others:* skip it, as a loop over the
  run-time table usually does, and a saved file quietly lacks it; or go over it whatever its
  visibility, as the table describes it (§13.2), which would let any generic function read and write
  private fields without `unsafe`. The cost of the choice: a function in a library,
  `fn dump<T>(x: &T)`, takes only structs whose fields are public. A trait's default is the way round
  it, and is what the user asked for.

## 4. A type that is no struct

**A union, an enum, a tuple, an array, a number: an error** (`DZ0932`). *Others:* a tuple's parts by
position, which packs already do (§8.7); a union's or an enum's variants, which would be
`T::variants`, with a `switch` to go with it. Neither is needed for the use this is for, and either
can be added without changing a program. A struct with no fields has no copies.

## 5. Leaving a copy early

**`break` and `continue` are an error in the block** (`DZ0934`), since what is written out is no loop.
*Other:* `continue` skips the rest of this field's copy and `break` the fields after it. It is easy to
build and reads as any loop does, but the same lines written by hand, inside a loop, would act on that
loop, and a reader could take either for the other. `return`, a loop inside the block and a label on a
loop outside it work.

## 6. What a write through it ends

**`x[f] = …` counts as a change to any field of `x`**: it ends every reference into what `x`'s fields own,
and the function says `kills x` (§6.7). *Other:* work it out for each instance, so a write of the one
`i32` field ends nothing. The clause a caller reads would then depend on the type.

## Left out

Reading a field's tag (`json:"hp"`), its index or the number of fields; `#for` over `f::Type::fields`;
variants, tuples and arrays; a `#for` outside a function, which would declare things; and one written
in a macro's `expand`, where `#for` is the macro's own (§12.3). Each can be added without changing what
is built.
