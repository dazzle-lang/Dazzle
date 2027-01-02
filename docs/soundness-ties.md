# Why ties are sound

The argument that a program the checker accepts never uses a view after the memory it points
into has moved or been freed (spec §6.7). It is a proof sketch, not a mechanised proof. It
says what each rule is for, what the argument assumes, and where it is thinnest, so that a
rule changed later can be checked against the reason it exists. Writing it found two holes:
T-0469 (section 6) and T-0470 (section 8), both closed since. It missed two, which were found by
running programs: T-1136 (section 7, "A view is a value kept in a place") and T-1138 (section 7,
the indices). Everything below holds as the
rules are written.

Read §6.7 first. This document cites its rules rather than restating them.

## 1. The claim

**Theorem.** Take a program the checker accepts, with no `unsafe` of its own. In every run
of it, every read or write through a view (a reference, a slice, a `&str`, a view struct,
a closure's capture) reaches memory that, at that moment, is allocated and holds the value
the view was made to reach: not freed, not moved, not reallocated, and not a union's or an
optional's payload under another variant.

The argument assumes the following trusted base. §1.1 lists each of these as a place where
the promise ends:

- **A1. `std`'s hand-written clauses are true.** The containers' `kills`, `in` and `sends`
  are written over `unsafe` bodies. A debug build checks them at run time (T-0116); nothing
  proves them.
- **A2. The C and C++ a program calls do what their recipes say.** That covers `frees`
  (of the pointer given, and of the place it was read from, `dz_flow/src/freed.rs`; a copy of it is T-0378's),
  `spans` and `keeps` (§15.1), and an `extern fn` result's elided `in`, which is anywhere in
  its one view input. A call with no clause to read kills everything reachable through its
  `&mut` and `^mut` arguments, which is sound only if C does not keep what it was given.
  Keeping it is what `keeps` must say. `tags` is believed too: a member it gives a value of the
  tag is there when the tag has it, and a write of either is `unsafe` (§15.2, D-0237).
  C writes its own globals as it likes, and is not trusted not to: a call that may reach C, worked out over the whole
  program with what is written through `Rc`s (`dz_flow/src/rc_writes.rs`, `into_c`), is a write of each global that has a tag or is a
  C++ object, and of what a parameter of such a type refers to (T-1146). One reached by a raw pointer, `&c::g_ptr^`, is `unsafe`'s.
- **A3. Moves are checked** (§6.4): no use after a move, no double drop. That is a check of
  its own; this argument rests on it.
- **A4. Placement keeps a region for as long as anything placed in it lives** (§14.6).
  Freeing a region is then the drop of what is in it, an event this argument already counts.
  Whether placement keeps that promise is a separate argument, and it is what `@home` and
  `sends` exist for, with one thing no clause says: that a function keeps what it is given
  where only the heap will do. That is read from the bodies of the whole program (T-0997).
  A region may also be emptied before its scope ends, where it is one of two a local's values are in
  in turn (T-0398): at `y = v`, the one `y`'s old value was in. What may be in either is two
  facts for each value placed there, made since `y` was last assigned, and held by `y`; at the
  assignment nothing but `y` and `v` may hold the first, and nothing but `y` the second, nor `v`, which could
  have taken a part of it; then the first is the second (`Analysis::turned`). A value that fails goes to the heap.
- **A5. A panic ends the program** (§9.8). No unwinding runs a `drop` at a point the analysis
  did not walk.
- **A6. The checker implements these rules.** This document argues that the rules are
  sound, not that `crates/dz_flow/src/ties/` follows them. The tests are the evidence for
  that (section 8).
  Since T-1434 there are two implementations, written apart: `ties/`, over the tree, and
  `steps/ties/`, over simple instructions. Since T-1452 the second decides, and this rests on it.
  The first gives the words of what both refuse, and decides alone four things: what is in several homes, what a raw pointer is of, a function made a
  value for a type whose `drop` gives back what it lends, and two arguments that lead to one place
  (`DZ0420`), which the second accepts of an `Rc` that no body called opens. It is the second's test besides: with
  `DZ_FIRST_CHECK` set, `dz check` refuses what either does, and `tools/fuzz_ties.py --newly`
  runs under AddressSanitizer what only the first refused.
  What C and C++ do, of which neither has a body, is a rule in each: C that runs may write any of its globals (§15.2), a method of
  a C++ class, with a destructor or none, gives what may be anywhere in the object, and a recipe's `frees` ends what refers to the place of the pointer.
  `tests/c_soundness` holds both to them.

The theorem does not cover leaks, which are not part of the promise, nor indices, which are
checked at run time in every build (§5.3).

## 2. The model

**Places.** A place is a root followed by steps. A root is a local, a parameter or a static.
A step is a field, an element (`[*]`, or one a known index names), the storage behind an
owning pointer, or a tie, which is a public name for a path (`self@items`). A part of a tuple is
a field like any other, wherever the tuple is; a clause cannot write one, so a kill in a part is
said there as one of the whole tuple (T-0942). Places form a
tree under each root. What a place owns is under it, in two kinds of memory:

- **its own bytes**: the value with its fields held inline, down to any owning pointer.
  This includes a short `String`'s text (`@text`) and every element of a fixed array.
- **what it owns behind pointers**: a `List`'s array (`@items`) and, through that, each
  element's own bytes.

**Views.** A view carries two places, as `crates/dz_flow/src/ties/body.rs` keeps them: its
**target**, what it means, and its **tie**, the place whose bytes hold the address it reads.
For `&xs[i]` the target is `xs[*]` but the tie is `xs@items`, since the element lives in the
array. A later view of what the element owns follows the target: `xs[i].as_str()` of a long
string is in `xs[*]@text`, which survives the array growing.

**A view is also a value, kept in a place.** A local, a view struct's field, a tuple's part, an
element of a `List<&[]T>`, or a slice made at `&mut xs[..]` that has no name, all hold one, and a
`&mut` to any of them can put another there. So a view got by reading a place is what the place
holds *at that moment*, not what it held when a reference to it was made (T-1136).

**Events.** A run changes what memory is valid only through these primitive events at a
place `Q`:

| Event | What dies under `Q` |
|---|---|
| a move or a drop of `Q` | everything: its own bytes move or are freed, and so is all it owns |
| a write of `Q` (assignment) | what the old value owned, and any payload whose variant may change; its plain inline bytes are rewritten in place. A C++ object with a destructor owns something, though no field shows it, and is another object after, so what refers to a part of it dies, and what refers to it whole does not (T-1147) |
| reallocation inside a `std` body | whatever that body's clause names (A1) |
| a region freed | the values placed in it, each already dropped (A4) |
| one of two regions used in turn emptied, as its local is assigned (T-0398) | the local's old value, just dropped, which is all it may hold (A4) |

**A kill ends a view** when the kill's place is the view's tie, or holds it (an ancestor),
and the kill's reach covers it. A kill strictly inside the tie does not end the view
(§6.7). This is `Origin::ended_by` with its `Reach`.

**Lemma 0 (the events are all of it).** In safe code, every way memory under a view's tie
can be freed, moved or given another variant is one of these events at a place covering
that tie. Three things make this true:

- **A write leaves plain bytes where they are.** `p.x = 1` changes the value at an address
  that stays valid, and any bit pattern written is a value of the field's type. This is the
  aliasing Dazzle keeps and Rust refuses: a `&mut` beside a `&` reading the same `i32` is
  defined, because the C that `dz_c` emits assumes nothing about aliasing. It writes no
  `restrict` and compiles with `-fno-strict-aliasing` (invariant 7).
- **A payload is the exception, and is counted.** A write of a union or an optional may
  change its variant, so a write's reach covers payloads. A write of the payload itself,
  through `if let &mut p = o`, changes no variant above it: it ends only what is in a payload
  further in. A payload has no place of its own, so a view counts how many payloads into its
  place it is (`Inside::layers`), and a write through it ends the views that are further in
  than it, or whose count is not known (T-0837).
- **Nothing else frees memory.** Safe code holds no raw pointer it can read or free (§5.2).
  Allocators and reallocation are `std`'s, under A1.

## 3. A function reaches only what its signature shows

**Lemma 1 (reach).** In safe code, an activation of a function can cause an event, or read
memory, only at places reachable from its own locals, its parameters and the statics it
names. There are no hidden paths into a caller's memory:

- **No raw pointer is followed** outside `unsafe` (§5.2). A pointer stored in a struct, the
  one way two names for one `World` could hide from the check, needs `unsafe` to use (§6.7,
  "What stays unchecked").
- **A pointer field that a tie names is memory of its struct** (T-1589), as an `own` one is: what `unsafe` vouches for is
  that the pointer is good while the struct has its value, and the tie says to whom the memory belongs. So it ends when the
  struct is moved into a call, written over, killed or dropped. In a view struct it is what the struct views (T-1137).
- **`&T` is read-only all the way down** (§5.2), so an argument given as `&` is the site of
  no event at all.
- **A view lives only where a reference does** (D-0093). It is never in a plain struct's
  field, a plain type argument, a union payload or a static (`DZ0517`). So a function cannot
  find, through the heap, a view of its caller's memory that the caller did not hand it. A
  container that holds views is itself a view (D-0136), lives in a local, and dies whole
  when anything it views is killed.
- **A closure is a view** (§7.8). It captures by reference, its captures are views placed by
  the same rule, and it kills nothing it captured (`DZ0438`). What it captured is kept in the frame that made
  it, so one that captured anything is never returned: a `view fn` a call gives is one the call was
  given, or a plain function. The check is told so by a name of its own for each such closure, `NameKind::Captures`, that the function value
  views beside what it captured, and that ends on each way out of the function, or as the passes of a `parallel for` do (T-1633). Without
  it only what was captured was asked about, and `self` outlives the call. So `in xs@*` says of a `view fn` in a result only which of those that are in `xs`
  it may be, and not that it may be a new one of what is in `xs` (T-1385, `Walk::shows_its_closures`). In a value of a type parameter
  it may be each that value has views of, and that is counted there (T-1631): whatever `T` is, what it holds came in by a call
  that was given it, and a closure its own methods made has not left them. So the closures of a view struct are those its fields show and those in its `T`s, and
  one kept beside a `T` is not one of the struct's. This rests on T-1633, and was false before it. Where a type does not
  show each that is in it, a trait's or a base's, it may still be of anything there.
- **What the functions a caller gave captured is one place, whatever their types** (T-1631, `Walk::caller`). One that captured others would have
  a place for each order of types on the way down, and a chain has as many as its steps allow. Taken as one, a view of any of them is a view of all:
  a body can end none of them, and what it puts in one it is thought to put in each, so what this loses is only which function of the caller's it was.
- **A function value is any that fits its type** (T-1368), a parameter's too. Its caller counts what the one it
  gives writes, against its own views; that this body gives it a view of an `Rc`'s value only this body knows.
- **A slice leads to its elements** (T-1368). Its place is its list's memory, `xs@items`, and an element is `xs[*]`, not under it,
  so that a kill of the memory and one of an element are told apart. What a call is given is asked for both.
- **A call given a view and a handle to the same `Rc`** frees nothing the view is in (`DZ0420`,
  D-0185). The callee's body cannot tell: it takes its parameters as separate. So what each
  function frees is summed over the whole program, by path, and a path left out is a hole.
- **A `drop` and a `clone` are calls** no line shows. Where one runs is `drop_points.rs`'s to
  say, and it must say every place: one left out is a view that outlives what it views (T-0795).
  What a `clone` copies is its receiver, so it may not free that either (T-1262).
- **So is the other code lowering runs**: a loop's iterator, a default, and what a `std` body
  calls of the program's, as `sort` does `cmp`. `implicit.rs` lists it, and what it writes through
  an `Rc` counts as a written call's does (T-0943).
- **An `Rc`'s value** may be reached from any `Rc` of its type, so the check takes every
  value of that type as one place (§14.5). That is coarse but never misses an alias.

## 4. Clauses say everything a call kills

**Lemma 2 (clauses cover effects).** For every function `f` with a body, every event an
activation of `f` causes (its own and its callees') at a place reachable from a parameter
or a static is covered by `f`'s `kills` clause, with the activation's arguments substituted
for the parameters. "Covered" means at or under a path the clause names, within the reach a
`&mut` allows: a function lent `w` can free what `w` owns but cannot move `w`.

*Proof*, by induction on how deep the event happens in the run-time call stack, counted from
`f`'s activation. The depth is finite at any moment, even under recursion.

- **Depth 0.** The event is an assignment, a move or a drop written in `f`'s body. The
  analysis records it among the body's kills. A kill the clause leaves out is `DZ0415`, so
  the clause covers it (D-0135).
- **Depth k + 1.** The event happens inside a callee `g`, called at a call `c` in `f`'s body.
  By induction, `g`'s clause covers it at `c`'s arguments. The analysis adds `g`'s clause,
  substituted at those arguments, to `f`'s kills, and `f`'s clause must cover that in turn.
  Substitution is sound because the event's place is reachable from `g`'s parameter, so
  from `c`'s argument, so (Lemma 1) from `f`'s roots. An argument whose provenance the
  analysis lost is refused in safe code (`DZ0436`, T-0275); it is never assumed to point
  nowhere. A value is taken to point nowhere only where the analysis knows it holds no view
  that dies (`exact`): a literal, a `const`, an aggregate of them, or what a call given only
  such returns, whose parts, a tuple taken apart, point nowhere too (T-0531).

The induction runs over the run-time stack, not over the call graph. That is why a
recursive function may assume its own clause while its body is checked: every actual event
sits at some finite depth.

**A change through a reference whose place is not known** kills the whole of what it is somewhere in, and ends
every view there but the reference itself (T-1229). What the change frees is owned by what the reference refers to, and no value
owns itself, so where it points stays: a cycle needs an `Rc`, whose kills are of its shared root. A
reference to what may hold a view is not spared, since that view may be of what is freed.

**Calls whose body is not known statically.** For trait methods, overrides, function-type
values and closures, the analysis reads the declared clause. Every body such a call can
reach has a clause covered by it: an implementation by its trait's (`DZ0573`), an override
by the method it overrides (`DZ0909`), a stored function by its function type (`DZ0568`).
Covering is transitive. Paths are compared as they are written, and for a view struct one thing is then
not covered: `self@*` is what it views, and `self.xs@items` under it is its own. An override and a function
that lend such a place are refused (`DZ0909`, `DZ0572`), and a caller who knows an implementation by its trait takes
the result to be in the struct as well (`lends_by_a_trait`, T-1656). A result's `in self@home` in such a clause is the receiver's home,
which the caller knows from where it placed the value, never from the value's fields, so a
base that owns no memory may name it for an override that does (D-0170), as a trait may for
an implementation; placement (A4) is held to it at both ends. A `sends` in one is a promise too, where
the `virtual` method's own body sends nothing (D-0271): a caller through the base places the value, and
ties what holds it to what it views, where the clause says, whichever body runs, and an override may send
no more than the clause (`DZ0909`). A clause cannot be widened by passing through a container, because
a function type inside a generic argument or behind `&mut` must match exactly (r169), so
`List<fn(…) kills l.lines>` is not a `List<fn(…)>`. A call into C reads its recipe, or
kills everything reachable through its pointers (A2). It may also run any function C was given, in
that call or before. What such a function kills through its parameters C gave it, which the
recipe answers for; a static it would kill is named by no clause of the call, so a function that
kills one is not given to C (`DZ0568`, T-1144). Until then the clause was dropped where the
function became a C function pointer, which was the one conversion that widened it.

**Statics.** A static is a root every function may name, so its kills are named in the
clause of every function up to an entry point (D-0094 point 7). A kill of a static is
therefore never hidden from a caller.

**Temporaries.** The value behind `&make()` is held by no name, but it is a root as a local
is: it is given one, and dies where its block ends (§14.2). Until T-0767 it had none, and a
view of it that outlived the block was taken to point nowhere. The same goes for a part of
one, for a slice of its array, and for a constant array that is made at each use. Which values
have storage of their own is decided in one place, `dz_check::storage`, which the checks and
the C both read, so the two cannot disagree on what dies (T-0769).

A trait object of a text or a slice is of a temporary too, where the reference it is made of does not say
where the view is kept: C holds that reference as the view, so the object is of a copy
(`storage::object_of_a_copy`, T-1377). It is so of an `x: &T` of a `view T` whatever its `T` is.

A value used where it is made, `make()` in `make().first()`, dies sooner: with its statement, or
with the branch, `or`, condition or block value it is made in, each a C block of its own. It is a
root too, for as long (`Body::made`, T-0910). Here the two could disagree: `on_its_own` in the ties
walk must be called wherever `nested` in `dz_c`'s `lower.rs` ends temporaries before the statement
does, or a view of one is read after it. With no drop it has only its storage to lose, a C local.

A constant and a default hand their value back from a function of their own, so what it views is
checked as a return is, with nothing it could be tied to: only what outlives every function. The
values `dz_check::lift` makes constants do; a view of any other is `DZ0553` (T-0771).

**An array taken as a slice.** `s = xs` writes no `&`, so nothing in the typed tree says a view
is made but the two types. `storage::arrays_viewed` finds each such array, and its place
becomes the view's.

## 5. Inside a body, the parameters are apart

Lemma 2 says what a call kills. To trust a callee's own analysis, which checks its body
once for every caller, one more thing is needed: the callee treats its roots as separate
places. A kill through `p` ends only views the callee reached through `p`.

**Lemma 3 (separation).** At every call, memory the callee's clause kills through parameter
`p` is reachable through no other argument (`DZ0420`, D-0094 point 1). That rules out an
argument pointing into it or one pointing at what owns it: `append_copy(&mut ys, &ys)` is
refused, and so is `&ys[0]` beside `&mut ys` when `ys@items` dies. By Lemma 2, what the
callee kills through `p` is within its clause on `p`, so no view the callee holds through
another parameter `q` is in it. The callee's assumption holds for every caller.

**Reachable is every step**, not only the first. An argument that is a reference to a view, or
holds one, reaches what that view points into, and so on: with `s` a slice of `b`, `f(&mut s, &mut
b)` gives `f` two ways to what `b` owns, though neither argument points where the other does. Until
T-1136 only where an argument itself pointed was compared, so `f` grew `b` and read `s`. What an
input leads to is now followed until nothing is added (`led_to`), and a call that may end any of it
through another input is `DZ0413`. A view struct's own fields are apart to its methods too, so
`W{ list: &mut xs, cur: xs[..] }` cannot be given to one that grows `list`. Calls that run at once
are compared the same way (`DZ0424`, section 8).

**And so is what is inside** (T-1369). An argument that points into a value the clause ends whole, `&w.bus` beside `&mut w` with `kills w`, keeps its address and loses what is
owned there, which the callee may be reading. It is refused where what it points at owns memory.

**Statics.** The callee's roots include the statics it names, so Lemma 3 must keep arguments
apart from those as well as from each other. Section 6 says how, and how it failed until
T-0469.

## 6. Statics are roots too: T-0469

A static is one of the callee's roots. Until T-0469, the one-argument rule compared
arguments only with each other, and two programs read freed memory and were accepted. Both
are now refused, each where the facts are:

- **The callee kills a static by name** (`read_and_grow(xs: &List<i32>) kills
  SCORES.list@items`, given `&SCORES.list`). The clause names the static, so the caller sees
  the kill and the argument reaching it, and the call is `DZ0420`, as for two parameters.
- **The callee only reads a static by name.** No signature says which statics a body
  reads, so the caller cannot see it, and the callee keeps itself apart instead: a kill
  through a `&mut` parameter ends the body's views into any static that may hold a value of
  the parameter's type (`DZ0413`). This is a superset of where the parameter can point. A
  static that cannot hold such a value keeps its views, so `add_name(names: &mut
  List<String>)` viewing a static of `List<i32>`s is still accepted.

The second shape, as it was accepted before:

```dz
#[main_thread]
fn grow_and_read(xs: &mut List<i32>) kills xs@items {
    let first = &SCORES.list[0]
    for i in 0..100000 {
        xs.push(i)
    }
    println!("{}", first)
}

grow_and_read(&mut SCORES.list)    // was accepted, and printed 15892688, not 5
```

Inside the body, `xs@items` and `SCORES.list@items` were separate roots, so the push left
`first` alive. At the call, the clause kills `xs@items`, no other argument reaches it, and
the caller holds no view of its own into `SCORES`. Now the push through `xs` ends `first`,
since `Scores` holds a `List<i32>`. Both programs are in `tests/errors/`.

The `Rc` case is the same shape, and is closed: the values of every `Rc` of one type and one
birthplace are one place, inside a body and at a call (§14.5,
`tests/errors/kill_beside_an_rc_to_the_same_value.dz`).

What makes birthplaces sound (D-0164, `dz_flow/src/births.rs`) is one rule kept in both
directions. A handle used anywhere the walk does not record as a flow into a cell goes into
the pool, and a cell written anywhere the walk does not see (a `&mut` to it given away, a
closure capturing it, a binding by a pattern, a parameter of a body not only called by name)
takes the pool in. The pool always holds `UNKNOWN`, so two handles neither of which the walk
followed always meet, and a guard on a handle with no birthplace found counts as `UNKNOWN`'s.
Fields are keyed by the struct that declares them, so a value of a derived struct read
through its base shares the set. `tests/flow/rc_birthplaces.dz` holds every way found for one
handle to come to hold another's value: a clone, one helper, a list, a field assigned from
another, a closure, a generic function, a swap through `&mut`.

## 7. Inside a body, the analysis over-approximates

**Lemma 4 (the walk).** At every use of a view, the analysis's set of origins for it
includes every place the view could point into on any path to that use, and every kill on
any path since the view was made has been applied to them:

- **Provenance is a may-set.** At a join after `if`, `switch`, `or` or `break`, states merge
  by union (`merge_state`). A view that may be in either of two places is checked against
  both.
- **A loop goes over what it was given at its start** (§10.4, T-1395), whatever the body puts where
  that was kept: the iterator's origins are the state's own, and no assignment changes them. The C
  must copy what the body may write, or it reads a slice this never saw.
- **What a `while` condition lends or holds ends as the condition begins again** (§6.5, T-1396), and not where it
  is made again: the C drops it there, before the condition's first call, on every pass but the first.
- **Loops run to a fixed point.** A loop body is walked again from the merged state until
  nothing changes. A loop that does not settle within 32 passes, or whose provenance exceeds
  64 places, is marked incomplete, and incomplete safe code is refused (`DZ0436`) rather
  than accepted. A `for`'s own iterator is read again at the head of each pass, so a body
  that kills what it iterates is caught on the next pass. So are its names (T-1304,
  `names_of_pass`): what each views is worked out from the state the pass begins in, and a name
  that copies a view its element holds, or copies through one, reads it there. An iterator that
  `get`s the next element by a closure, or that is the program's own, reads all that it leads to
  (`steps_over_views`); one of `std`'s over a container does not read the views in it.
  A walk, `cur = c.next`, goes on from a longer path at each pass. It is widened (`widen`, T-1305) to
  anywhere under the tie of the place it went on from, which every kill that ended the longer path
  ends too, and through which a kill is one of the whole tie.
- **A parameter's kills are looked for wherever it leads.** The body answers for what is ended at a
  `&mut` parameter, through a view taken by value, and through a `&` or a slice that lends a `&mut`,
  at any depth (`lends_mutable`, T-1306), which cannot end memory of its own. What a call's
  clause ends at or past a `&mut` that the caller's array, optional or list holds is ended in what
  that refers to (`ended_in_elements`). A `List<&mut List<i32>>` names its memory and its elements'
  alike, so a kill of `t@items` ends both. Neither, where the callee is generic in the element, and
  so can end nothing in it, unless a bound of it has a method that kills.
- **A clause says the same to the body and to the caller** (T-1308). One that stops at a view struct is
  for the struct written over: the caller ends nothing its fields refer to, so the body may end nothing
  there under it (`is_behind_a_field`), whatever else it kills of the struct. Which clauses the caller
  counts is one function that both ask, `says_what_is_behind`. A caller that cannot see the body, by a
  trait, a `virtual` method, a bound or a function type, is told less than the body's own clause
  says, and takes the struct whole for all that its fields refer to (`is_widened`).
- **A caller ends all that the clause covers, however many references down** (T-1361). A body is held to its clause by
  places, and a place under `x` goes through every reference there, so the caller walks the same path in its own state,
  through what each `&mut` and slice there refers to, and ends everything under where it stops (`ended_through`). It stops at
  a view struct, as the body does.
- **What a slice is of is followed by the clause only where the types agree** (T-1362). `rows[*]@items`, `rows` a slice of `l`, is `l[*]@items`. A tie does
  not say which part of its target a slice covers, so the elements at the target must be of the slice's type; if they are not, all of the target ends.
- **A kill through a loop's name leaves that loop's iterator** (T-1148), which rests on ownership being a tree: the item is in the one thing the iterator refers to, so what the item
  owns does not own that thing. It needs that the iterator refers to one thing (two may be a list and a list in it), that the thing lends no `&mut` (items of a `List<&mut T>` may own each other),
  and that `get` gives what is `in self`, which its trait's clause says. An iterator with a raw pointer in it is not spared.
- **Indices are told apart only when they provably differ**, and only of an array or a container of
  `std`, which gives the element it is asked for: a program's own `Index` is a function, and what it
  gives is where its signature says (D-0272). Two literals that differ, or
  one non-`mut` local plus two different constants. Such a local keeps its value until its
  binding runs again, at which point every index naming it is forgotten (T-0168).
  Arithmetic wraps (§5.1), so an offset is used only below half the index type's range,
  where two different constants never meet (T-0390). An index names an element only while the
  elements stay where they are. `swap`, `reverse`, a sort and `insert_at` move them and free none, so
  their clause, `kills self@items`, is that of `push`, and a view of what was `xs[0]` outlived `xs[1]
  = …` (T-1138). A call that kills a container's storage now makes every index into it any index, but
  for the few of `std`'s methods that only add at the end, which `keeps_order` lists: a name on that
  list is trusted as `std`'s clauses are (A1).
- **A `#for`'s field is any field** (§13.6). `x[f]` is checked once, for whichever field a copy
  names, so its place is `x` and one step that meets every field of `x`, a named one included: a
  view through `x[f]` may be into any of them, and a kill through it reaches all of them. What is
  owned under it is not told apart further, and a clause can only say `x`. The block is walked as a
  loop's, since a copy follows a copy. Only the names of the fields differ between the copies, so
  what holds for any field holds for each.
- **What is kept in a place is a may-set of its own** (T-1136, `ties/body/stored.rs`). Four things
  make it one:
  - *Every place that can keep a view has a name here.* A local has its own. A slice, a `&str` or a
    closure made at a `&mut` is given one, as other temporaries are (section 4), so that `let mut p =
    &mut a[..]` is a reference to it and not to `a`. A parameter's contents, which the caller owns,
    are given one for as long as the body runs. An array of references a loop walks, `[&mut s, &mut
    t]`, has one, and so its element is a reference to `s`, not what `s` views. In a constructor a
    reference field stands for what it was bound to.
  - *A write reaches every place it may.* `p = v`, a field or an element of what `p` refers to, a
    call that `sends`, a closure's: each adds `v`'s places to every place `p` may refer to, through
    as many references as there are. Only a write to one whole local, that no other place could be
    meant by, takes the old ones out; any other leaves them.
  - *A read is of what is there.* A view read through a reference, `p[0]`, `p.len`, `for x in p`, `let
    s: &[]T = p`, or by a call given `p`, has the origins its place holds now, and a dead one among
    them is `DZ0413`. A load whose place is replaced whole reads nothing.
  - *A result may be any view its input leads to*, where its type can hold one, whatever the `in` it is
    `in` names: the callee may have read it from there.
- **Results say where they point.** Every result that points says `in` (`DZ0439`). The body
  is held to it (`DZ0414`), and a caller ties the result to the substituted places. `@*`
  means anywhere under a place, and is taken that way. A view struct names a tie for each
  thing it views, and a constructor fills each with `into @t`. A struct over an argument
  with no `into` is `DZ0414`. What a base's constructor keeps by its `into`, the derived struct's keeps, and says
  so. A plain struct is a view only by a `view T` given a view, and says no `into`: its value is in all its
  constructor was given of a type that names `T` (T-1231).
- **A drop reads views.** A value whose `drop` may read its views uses them where it is
  dropped or overwritten, so a view struct with a `drop` outliving what it views is
  `DZ0413`. So does a temporary, as its statement ends, as a branch that made it does, and on each
  jump out before that (T-1322).
- **A `drop` has no clause, so it ends nothing of the caller's**: no static (D-0270), and nothing past
  the first reference on a path from `self` (`ends_lent`, T-1320). Lemma 2 then holds of it with an
  empty clause. Nor may it hand a view on through a `&mut` field, since no `sends` says so (T-1321).
- **What is put in a value may leave by a `&mut` in it** (T-1321, `ties/body/lent.rs`). Whether it does is
  asked of the whole path and not of its root, and a path the types cannot follow is taken to. Views
  and owned memory ask the same question, the second to be placed where the list it goes to is.
- **A drop takes back what was lent** (D-0226, T-1119). The theorem above is about memory, and a
  guard's promise is about a right: the texture's bytes are still there once it is unlocked. So a
  value got from a view struct with a `drop` carries that struct's place among its origins, as a
  *lender* (`ties/body/guards.rs`), and a move, a drop or a write of the place ends the value.
  Four things make the set of lenders a may-set too:
  - *Where one is made.* A view leaves such a struct in three ways: a field read, a call lent it,
    and a loop over it. Each adds the struct's place. A call adds every one met on the way from
    an input to where its `in` says the result is, and every one held in what is there. An input
    the result is not `in` adds none, which rests on the callee: its body is held to its `in`.
  - *Where one is lost.* Nowhere but at a type that can hold no view. A lender is kept among the
    value's views, so it goes wherever they do: into a list, a closure, an optional, by `sends`.
    A value that lists only lenders is still one the walk lost (`Value::points_nowhere`).
  - *Which types count.* A `view T` and a trait's value may be one. The exception is a `T` taken
    by value that the result is `in` (`guards::handed_on`): the body takes it that it is none, and
    every place that gives the function its `T`, a call or its name as a value, is held to that by
    the same signature, `T`s given on by another generic body included. A `&Base` may be of a struct with a `drop` the
    base has not, so the type at the place counts beside the expression's.
  - *Which one it is.* An element may change places with no kill (`swap` kills nothing, T-0456),
    so one in a list, an array or behind an index is the whole list, ended by any of them ending.

**An `Rc`'s guard is a lender too** (T-1323). That writing over an `Rc` is no kill rests on every view of its
value being held by the strong `Rc` that `if let` or `or` took. So each view got through one carries it, and ends as
its block does (`Exit::Guard`): at the end, and on every jump out. It is ended by nothing else, being no place a
program can name. The value's own place, one for every `Rc` of a type that may share it, is not ended by it.

**A static is a source like any other** (T-1366). A view of a static's own memory stored in what a body was lent or captured is a
send, held to a clause as a parameter's is, and refused where there is none to write: in a closure and in a constructor. A static
holds no view (`DZ0517`), so one read from it is always of its own memory.

**A guard left out is a claim about the handle** (T-1365, `ties/body/replaced.rs`). The lender above ends with its block, whether
or not the C holds a count for it, so leaving the count out is right only while the handle stays as it is. That is no kill, so no
clause tells it. A handle in a local of the body's own is written by the body, by a `&mut` seen at a call, or through one kept, which is noted
for the whole body whatever its order, since a closure made after a block may run in it on the next pass. Any other is
reached by its type, as an `Rc`'s value is, and the whole program is asked what may replace one.

**An iterator is a view of what it walks, and its items are references into that** (T-1143). A `for` over
`m.values_mut()` asks what the iterator views. The answer used to stop at the last view, so for a map of slices it
was what the slices view, and a store through the loop's `&mut x` was kept there and not in `m`. Where a name of the
loop refers to something that keeps a view, what the iterator points into is one of the answers now, `m` beside what is
in it: the first is where a store goes, the second what a read gives. Both are in the set, so both ending is caught.

**A receiver that is a reference is what it refers to** (T-1151). A result `in self@items` is placed by where the receiver is, and for
`h.k.at()` that was the field `h.k`, which holds the reference and not the value. The kill of `t` met no origin under `t`. A name for a
reference was always looked through; a field, a part and an element that is one is now as well.

**An element that is a reference is what it refers to** (T-1350). `a[0]`, with `a` an array of references, names the slot, and as a value it
is what the slot keeps. So is `&a[0]`, since there is no reference to a reference. Both gave the slot, whose kill is the array's end and not that of the memory.

**A view struct stands for what it views wherever it is** (T-1352). A result of a method, `in self` or `in self.v`, is in what is kept at the receiver's place. For a field or an element the walk
took the place itself, which is where the struct is and not what it views. What is kept in a parameter is what the caller put there, named by the parameter's place, and what this body did, and a read gives both.

**A field's own views** (T-1354). A result `in self@a` is in what the field was given only if nothing can have been written to the struct since: a local that is not `mut`, of a type none of whose fields leads to
views that can be changed (`stays_as_made`). A constructor's body is held to its `into` clauses (`DZ0414`), so what each names is what the field has.

**A reference to a view is at two places** (T-1140). `-> &mut &[]T in p` says the result is in what `p` views, and it is also `p`'s own place: a store through it is
kept there, and the place may end first. The caller has always added the place where the result's type refers to a view (`in_what_it_views`), so the body may return it, for `in p`
of a parameter that is a reference. Four things hold that up:
- *The two ask one question.* The body returns the view's place only where `leads_to_views` holds of the result's type, which is when the caller adds it. A method of a trait is
  called by what the trait declares, `-> Item`, which does not say so, and there the place is refused as before (`callers_know_of_the_place`).
- *A by-value view has no place that lasts.* `p: &[]T` is a copy, and `&p` is refused.
- *A path through a view field has a place too.* `in p.text`, `in self@a` and `in self.rows@items` were taken to be in what the field views and nowhere else. Where the result's
  type may refer to a view the field keeps (`may_refer_into`: a type it can be read as, in the field or in what the field owns), the field's place is added, whole. Too many types
  say yes to that and none that should says no: it compares as an assignment does, so a `&&[]T` to a `&mut []T` counts.
- *A view struct made where it is used has a place too*, `Cursor{ … }.over(s).seek(2)`, where a method called on it gives back a reference to a view or stores one (`views_lent`,
  `ties/held.rs`). With none, what `sends` put there was lost.

A write through the result adds to what the place holds and takes nothing out, since the result is in more than one place, so a view put back through it does not make the
reading valid again.

**Why T-1136 was missed here.** This section said that the set of origins of a view includes every
place it could point into, and gave the reasons for joins, loops and indices. It never asked where
the set comes from when the view is *read through a reference*. The walk took it from the reference,
as it was made, and the sentence was false for one spelling: a `&mut` whose referent the walk had no
name for. The tests had each half, a store through `&mut s` and a read of `s`, and none a referent
with no name. The question to ask of any new way to hold a view is the one above: what place keeps it,
who can write there, and does a read look there.

**What is in a value is in all that holds it** (T-1370). A result that is somewhere in an input dies with the input's own memory and with the memory of whatever the input is an element of. One origin
has one tie, so there are two, and what is read through the result has both (`anywhere_in`).

**Putting it together.** Suppose a view `v` is used at a point where its memory has died.
By Lemma 0, some event `e` at a place covering `v`'s tie caused it. Either `e` is in the
body that holds `v`, so Lemma 4 applied it to `v`'s origins and the use is `DZ0413`. Or `e`
happens inside a call in that body, so Lemma 2 puts it under the call's substituted clause,
which the walk applies the same way. Or `e` happens in a caller while `v` lives in a callee,
which cannot be: the callee's activation is on the stack, and its caller is suspended.
Lemma 3 covers the remaining case, `e` inside the body through a root other than the one
`v` came through. With statics among the roots (section 6), that leaves only the trusted
base.

## 8. Threads

§22 extends the promise across threads by reducing them to the single-threaded argument.
Memory another thread can see is, for that span, owned by one thread, frozen, or behind a
type that synchronises (§22.1). "Frozen" is a statement about ties: nothing writes or kills
that memory while the threads that share it run.

- **Two calls that run at once may not both reach a place one of them writes** (`DZ0424`,
  §22.3). That is Lemma 3 again, applied between calls instead of between parameters.
- **A `parallel for` pass writes only its own element** (`DZ0430`, `DZ0433`). A function
  that lets another thread write a parameter says so with `lends`, and its callers keep that
  argument apart from their others (§22.12).
- **An `Rc`'s value is written on another thread only where a body writes through a
  handle** (D-0162, D-0165), which the compiler works out over the whole program. A handle a
  call is lent as `&mut` or holds in its element is otherwise read: replacing it writes the
  place that holds it, which the rule between calls sees as the argument's own, and dropping it
  lowers an atomic count (D-0154), so the value is freed only once no thread holds a handle.
- **What crosses is `Send` or `Share`** (§22.2), and `&` is read-only all the way down. So
  a shared `&` is the site of no event on any thread.
- **`spawn` takes no views**, only values, so no thread outlives the frame its references
  point into.
- **A closure's captures are arguments too** (§22.7): a captured `&mut` crosses into one
  call only, a captured `&` only if it is `Share` (T-0470). A closure the block
  itself calls is held to the same, and so is one a function calls in a block of its own, which
  says `lends f` (T-0929).

Under these rules, no event on another thread can reach the memory a view on this thread
depends on while the view lives. Each thread's run is then a single-threaded run as far as
its views are concerned, and sections 3 to 7 apply. The trusted base grows by `std`'s
hand-written `Send` and `Share` implementations, the same kind of trust as A1. Thread
sanitizer runs in CI on both clang and GCC.

## 9. What would make this stronger

- **An executable oracle.** A debug build could tag each view with the generation of the
  allocation it points into and check the tag on every use. That would turn the test corpus
  and the fuzzers into a search for programs the checker accepts and the run refuses. CI's
  sanitizer job finds use after free only where a test program happens to commit one; a
  generation check would also catch a stale read that a later allocation at the same
  address hides.
- **A mechanised core.** Places, the four events, clauses, and the one-argument rule are a
  small calculus. Lemmas 2 and 3 are the parts worth a proof assistant, since they are what
  every caller relies on and no test can cover every caller.
