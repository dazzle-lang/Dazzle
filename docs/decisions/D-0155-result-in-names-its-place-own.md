---
id: D-0155
title: A result's in names its place's own bytes, and says one; a view struct's ties are filled with into
status: decided
revises: D-0093
---

**Decided 2026-12-07, by the user**, from a report by a session writing a real program: an
undo `Edit` guard over a list, handed out by `Editor.begin()`, died at its second use,
because a push through it ended it. So did any accessor, `fn xs_of(b) -> &mut List<i32> in
b.xs`, at its second use, and a function returning its input. T-0460 holds the design and
its build order.

**The question.** A result `in w.hero` named everything `w.hero` owns, and a result with no
`in` anywhere in its one view input. A caller reads only the signature, so it could not
place a change made through the result more exactly than "somewhere in that place", which
ended every view into it, the result itself among them. Nothing a signature could say was
narrower.

**The decision.**

1. **A place an `in` or a `tie` names is that place's own bytes**: the value with its
   inline fields, not what it owns behind a pointer, which a path goes on to name. A
   `kills` path keeps its meaning, the place and everything under it. A view is ended by a
   kill of its place or of anything holding it, not by one strictly inside it. So a change
   made through a reference never ends that reference. The body is held to it (`DZ0414`).
2. **Every result that is a reference or a view struct says `in`.** No `in` is an error, and
   `dz fix` writes the narrowest the body gives: `in w.hero`, not `in w` (the user's call
   over the wider one: a result of another type than its place is somewhere in it, but a
   caller cannot tell where).
3. **`@*` is anywhere under a place, what it owns included**: for a trait method, which has
   no body, or a `pub` function keeping room to change. It ends a result's `in` and is
   written nowhere else (`DZ0914`).
4. **From four places under one parameter, `dz fix` writes the parameter**, as it does for
   `kills`.
5. **A view struct names every tie, and its constructor says which tie each argument fills,
   with `into`**: `pub Edit(list: &mut List<String> into @list)`. A bare `@t` is a tie of
   the value being made. An argument with no `into` is only read, and the struct is not tied
   to it. A function building one over its parameters writes the same, `fn merge(a: … into
   @into, b: … into @from) -> Merge`, and a method handing one out says where its ties are
   with `in`, `-> Merge in (self@a, self@b)`. `into` rather than `in`, the user's call:
   `in` says where a reference points, and the argument goes into the tie. `into` is a
   keyword only there.

This revises **D-0093 point 3**, "one tie for everything its fields view": a view struct has
one tie for each it declares, and is alive while all of them are.

**Rejected.**

- *Keeping `in` as "everything under the place" and exempting the reference a change is made
  through* (proposed as a task, never built): it mended accessors but not the guard, whose
  change goes through another reference, and left a signature unable to say where a result
  is.
- *A struct with no tie keeping one unnamed tie* (option B): shorter for the iterator
  adapters, but a constructor's every reference argument would tie the struct, one it only
  read included, and the signature would not say which.
- *`ties @list = list`, `is @list`, `as @list`, `= @list`* for filling a tie: not the clean
  `in self@items` form the language uses, a type test, a cast, a default value.
- *Lifetime parameters*: D-0091 and D-0142 settled there are none. A tie is the place itself,
  named.

**Point 2 reaches function types, not `extern fn`** (decided 2026-12-07, by the user, T-0465,
option b of three). A function type, `fn(a: &T) -> &T`, is written by hand and read by every
caller, so it says `in` as a declaration does: with no body to say less, `dz fix` writes `in
a@*`, which is what no `in` meant. An `extern fn` is C's and its signature the importer's, so
its result with no `in` stays anywhere in its one view input: a clause there would only
restate that. Rejected: every `extern fn` saying it too (a), and neither saying it (c).

**Built.** Points 1 and 3 (r227, T-0460), with T-0461 before them; points 2 and 4 (r228,
T-0463); point 5 (r229, T-0464); point 2 for function types (r230, T-0465). A function that writes `into` and no `in` is in its
`into` arguments, as an `in` over them says, and its body is held to that.
