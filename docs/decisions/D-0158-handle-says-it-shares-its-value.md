---
id: D-0158
title: A handle says it shares its value with a marker trait, not by its name
status: decided
---

**Where it stands.** Proposed on 2026-12-10, after T-0527. **The user chose** the approach,
the name `SharedHandle`, that the handle conversion moves onto a trait too, and that only
`std` may implement that one for now. The conversion trait's name, `ConvertsToBase`,
was confirmed on 2026-12-14, so the whole of it is decided. On review (same day) three points of the first draft were
dropped or narrowed, below, with the user's agreement: the marker means nothing for threads,
a `Nullable` type gets no default by it, and it covers what a guard reaches only. To be
built after the 0.5 plan (T-0528): no hole in safe code waits on it, T-0527 having closed
`Rc`'s.

**The problem.** The ties check is sound for shared ownership only because it knows that
two `Rc<T>`s may hold one value (D-0094 point 2), and it knows that by looking up the names
`Rc` and `Weak` in `std`, in about ten places in `dz_check`, `dz_flow` and `dz_c`. Two things
follow:

- A type the program writes for itself, with `unsafe` as `std/memory/rc.dz` is written (a
  counted handle, an arena's generational handle), gets none of it: two of its handles may
  reach one value, the checker takes them as apart, and there is no way to tell it
  otherwise. The hole T-0527 closed for `Rc` stays open for such a type, and its author
  cannot close it.
- What makes `Rc` safe is spread over name matches no one can read in one place, where a
  rule of the language should be.

C++ checks none of this. Rust's `Rc` needs no such knowledge, because it hands out only
`&T` and a value is changed through `RefCell`, checked while the program runs. D-0094 chose
no flag at run time, so Dazzle's checker must know which handles share. Rust does give a few
library types meaning by a mark the compiler reads (`UnsafeCell`, `Box`, `PhantomData`):
that is the shape proposed here.

**Proposed.** `std` declares a marker trait, empty as `Send` and `Share` are; `SharedHandle`
(the user's choice):

```dz sketch
/// Two values of a type that implements it may reach one value: what its guard reaches
/// (`Nullable`) is one place for the type, to the ties check (spec §6.7, §14.5).
pub trait SharedHandle: Nullable {}

impl<T> SharedHandle for Rc<T> {}
```

- **What the checker reads from it.** The value a guard of a `SharedHandle` type reaches is one
  place per type, as every `Rc<T>`'s is now. A handle whose guard is of a `SharedHandle` type
  reaches that place too, which is how `Weak<T>` needs no `impl`: its guard is an `Rc<T>`.
  A call that may write through such a handle ends views into that place (T-0527).
- **It is what the guard reaches, and nothing else.** A handle that hands its value out
  through a method, `fn get_mut(&mut self) -> &mut T`, ties that view to the handle, and a
  write through another handle does not end it. Such a method's `unsafe` body promises the
  value is reached through that handle alone, which a shared handle cannot keep: the spec
  says a `SharedHandle` hands its value out through its guard only.
- **It means nothing for threads.** `Rc`'s counts are made atomic where parallel code
  reaches one (§22.4) by `std`'s own code, which the compiler builds so; it cannot do that to
  a program's counting. A program's handle crosses no thread unless `Send`/`Share` say so,
  and they are worked out from its fields: raw pointers make it neither. The atomic counting
  stays `Rc`'s.
- **Safe code never needs it.** Two handles reach one value only through raw pointers, so
  only `unsafe` code can make such a type; forgetting the `impl` is that code's bug, as
  forgetting `UnsafeCell` is in Rust. A handle made safely, an arena's index used through
  `arena.get_mut(h)`, is reached through a parameter the clauses already follow.
- **Anyone may implement it**, unlike `Send` and `Share`: it only ever makes the checker
  assume more aliasing, so it can refuse more programs and never accept one more. A wrong
  `impl` costs refusals, not safety.
- **Converting to a base moves too** (the user's choice): `Rc<Button>` as `Rc<UiElement>`
  (§14.5, 18.64) is allowed for a type implementing a second trait, `ConvertsToBase`, not for the names `Box`, `Rc` and `Weak`. Only `std` implements it for
  now (below); `Box`'s implementation keeps its `virtual` rule (`DZ0588`).
- **What stays on the names**, speed only: leaving an `Rc`'s guard out (T-0002), and
  `Rc(…)` taken as allocating on the heap by placement. These are like `List`'s and
  `HashMap`'s, which the compiler knows by name only to make them faster, never to keep
  them safe.
- **Defaults stay on the names, not on `Nullable`** (dropped on review). A field of `Box`,
  `Rc` or `Weak` needs no default because their fields are `null`. Exempting every
  `Nullable` type would skip both its `no_default` and the check that one of its
  constructors is reachable (`missing_default_within`), so a program's own handle could be
  made without the constructor its `unsafe` code relies on. It may move onto the `std`-only
  conversion trait, which only those three implement.

**Who may claim the conversion: `std` only, for now** (the user's choice, option 2 below). It is a promise the compiler cannot check. A
`Handle<Button>` used as a `Handle<UiElement>` is sound only if dropping it still drops and
frees a `Button`: `Rc` keeps how to drop its value in its allocation, so it converts to any
base; `Box` drops through the vtable, so it converts only to a base with a `virtual` method
(`DZ0588`). A program's own handle would promise the same of its own `unsafe` drop. The
compiler can check the layout (`T` reached only through one pointer, so the conversion moves
no bytes), not the drop. `SharedHandle` needs no such care: it only ever refuses more.

1. **`unsafe impl`**: a trait may be declared `unsafe`, and implementing one is written
   `unsafe impl`, a promise found with `grep` as an `unsafe` block is. New syntax; it would
   also let a program implement `Send` and `Share` by hand, which r150 leaves to `std`.
2. **`std` only for now** (chosen): the trait is declared and `Box`, `Rc` and `Weak` implement it, so
   the compiler reads the trait and not the names, but only `std` may implement it, as
   `Send` and `Share`. A program's own handle can be given it later with option 1.
3. **Safe to implement, with the compiler checking all it can**: the layout, and that the
   base has a `virtual` method, as `Box`'s rule; the drop is trusted. Unsound if the drop
   is wrong, with nothing in the source saying so.

**Changes, once decided.** §14.5 (the `Rc` rule says "any type implementing `SharedHandle`"),
§14.4's list of `std`'s traits, §21. Built by T-0528.
