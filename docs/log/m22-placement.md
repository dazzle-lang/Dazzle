# M22: placement finished

What §14.6 still said was "not yet" when 0.3 was planned: owner arenas (T-0120), frame
regions (T-0139), result placement for `virtual` methods (T-0141), more skipped drops
(T-0147), by-value parameters across modules (T-0142), a list in a region growing in place
(T-0201), and a memory budget or no heap (T-0143). The user moved them into 0.3 on
2026-11-18, as M22 (spec §19).

## Two regions used in turn (T-0398, r551; 2027-01-01)

A local replaced whole on every pass of a loop was the last large kind of value the heap had only because a region ends too late. It has two
regions now, and the one the old value was in is emptied as it is replaced. Three things were not as first thought:

- One region for it was already bounded, since T-1546 uses freed blocks again, and was slower than the heap. What two of them buy is the emptying in one step, not memory.
- They cannot be on the region stack. Two that are emptied in turn never both end, so the top only climbs.
- The proposer's rules cannot say when it is safe, and did not need to: a part taken out of the old value may be anywhere by the time the local is replaced. The region check follows that already.
  Each site is there twice, as what was built since the last assignment and as what the local holds, and an assignment renames the first to the second. So the check refuses what the proposer
  places for this one reason, which the test that they agree now lets through.

## A literal's defaults run last (T-1236; 2026-12-25)

A literal's values are now lowered as a call's arguments are where defaults follow (`args_before`), and its defaults as a call's
(`defaults_in_order`). Both hold everything in temporaries, which would have changed the C of every literal with a `List` left out,
so it is done only where the order can be seen. That was the larger half of the work: whether a default is "quiet" is asked of its
body, and `runs_code`, which was there, answers for a reset and says yes to `List()`.

## A static is no local of a closure's (T-1235; 2026-12-25)

A place's root may be a static, which has the number of no local, and `body.local` of one panics. The report for a closure
asked for its name. Whether a closure is in a default is not in its owner, whose parent may be a function with the closure in a
parameter's default, so `check_body` carries it down.

## `&m_data[i]` is no address in a container of references (T-1234; 2026-12-25)

There is no reference to a reference, so in `List<&i32>` the generic body's `&m_data[at]` is the element. What moves elements as
bytes needs where the list keeps them, and counts it in bytes. A body in `std`, or in a program's `unsafe`, that gives `&p[i]` to C or
to `memcpy` for a `view T` has the same trap.

## What a constructor keeps, its value views (T-1231; 2026-12-25)

A `view struct`'s constructor says `into` for what it keeps, and its body is held to it. Two ways to keep a view went round that:
through the base's constructor, whose own `into` nobody read, and in a plain struct's field of a `view T`, where no `into` is asked. The first
is held to the rule as a field of its own is. For the second the caller assumes the most: `Kept<&str>(a, &b)` is in everything given
of a type that names `T`. A plain struct whose base is a view was one no rule placed as a view; it must now be a `view struct`.

## `sends` on a `virtual` method is a promise (T-1232, D-0271; 2026-12-25)

The base's body is let off sending, and nothing else changes: placement and the ties already read a `virtual` method's clauses and
never its body, since an abstract base has none. `dz fix` for a body that sends more keeps the promised pairs.

## What `append` hands over is the elements (T-1230; 2026-12-25)

`sends other[*] to self` held `self` to `&mut other`'s own view, `other`, where what goes over are the views kept in
the elements, and none where they can hold none. A first version asked it of the parameter's peeled type and lost `push(refs[0])`, where the
reference is what is given: `tests/errors/append_of_views_ends.dz` ends with it.

## A change through a reference does not end that reference (T-1229; 2026-12-25)

Where a reference may be anywhere under a value, a change through it kills the value whole, and the
reference was one of its views. What the change frees is owned by what it refers to, so it stays: `Analysis::through` holds the
local each input is reached through, and only for the kill that the clause names by that input. A static killed by the same
call, or another argument's kill, ends it as before.

## A `Box` an index reached is a place (T-1228; 2026-12-25)

`units[0]`, a `Box<Unit>`, was no place to `box_handle`, so what `if let &mut u = units[0]` bound was somewhere in the box, and each write
through it ended it. It is `units[*]@value` now. Its value is taken from the one walk of the guard's call: a second
would have counted the index's own effects twice.

## A program's own `Index` is a function (T-1233, D-0272; 2026-12-25)

`xs[i]` was given the place `xs[i]` for any `xs`, true of a container whose elements are its own. Of a program's type the
place is what `index`'s signature says, `r.items[*]`, and a kill of `r.items` never reached a view under `r[0]`. It was there
from the start.

## `self` is a parameter and not an argument (T-1227; 2026-12-25)

`births.rs` paired a call's arguments with the body's parameters from the first, and a method's first is `self`: each argument's
birthplaces went to the parameter before its own, and a view of an `Rc`'s value outlived a write through the last. The defaults of a method's
parameters were off by one the same way.

## A constructor's clause is checked where a method's is (T-1226; 2026-12-25)

The checker built a constructor's signature anew for its body and left the clause out, so what was wrong with one was found by the
ties check, which could say only that it cannot follow it.

## A base's defaults are its constructor's to run (T-1225; 2026-12-25)

A constructor began at every field's default, the base's with them, and `: Base(…)` built those again over the
first, once more for each level. The base's fields are now left at zero until it has run. A base with no constructor is
built by nothing else, so its defaults stay the derived constructor's.

## An array spread into a call is lent (T-1224; 2026-12-25)

`..names` was the array by value, a move, into a parameter that is a slice and owns nothing: no one dropped it. It is now what `..names[..]`
is, for any place that holds an array. What it views is followed as any slice is, so a struct that keeps it is held to `names`.

## Storing into an optional says that it is there (T-1223; 2026-12-25)

`held = make()`, a `T` into a `T?`, writes the payload in place, and that branch of the assignment did not set the
flag that says the local is there again after a move out of it. So the value was never dropped. It also asked one flag where the old
value's parts have their own.

## A default kills no static (T-1222, D-0270; 2026-12-25)

The ties check takes what a call kills from its signature, and nothing calls a default: `let x: T` in a
generic body, `resize`, a literal and a call that leaves an argument out each run one. So `= next_id()` that
cleared a thread's list freed what the caller was reading. Following a default's kills to each place its
value is made cannot be done for a generic, whose `T` it does not know, so a default is refused one instead,
`DZ0442`, as a `drop` is. The constructor `let x: T` runs, one that needs no argument, was the same hole with
a clause on it that no caller read.

## Every place a body starts from is walked (T-1221; 2026-12-25)

A constructor's `: Base(l)` and a parameter's default are expressions of the function's body that its
block does not reach, and the moves, the drop flags, the ties, `#[no_heap]` and placement all began at
the block. So the base kept `l` and the constructor dropped it, and a default's block was checked for
nothing. `Body::roots` lists where a walk starts, by a pattern that names every field of `Body`, and
`every_root_of_a_body_is_checked` puts the same mistakes in each. A default is checked as a field's is,
through `lift::default_values`, which makes a body of it. What a base's arguments make cannot go in the
body's own region, which opens after them: it goes where the value being built does, or on the heap.

## A call inside a literal is seen by what orders a call's arguments (T-1220; 2026-12-24)

C runs a call's arguments in any order, so `args_as_listed` puts one in a local when a later one has
a call, and it asks `Expr::has_call`. A literal's fields were C text, `.n = say(0)`, and text answered
no: `show(Name{ text: String(first) }, wipe(&mut names))` ran `wipe` first and printed freed memory,
with clang and gcc. A designated initialiser and a brace list are now expressions, `Expr::Init` and
`Expr::Braces`, and `Expr::raw` asserts in a debug build that its text holds no call, which found nine
more places over the corpus. The assertion is what keeps this from coming back: a new `format!` with a
call in it fails the first test that reaches it. A literal that reads what a later argument writes was
wrong too, with no call in it to see, and is put in a local by what it reads.

## A default's function takes its function's placement (T-0724; 2026-12-16)

A default that is not a literal is emitted as a function of its own, whose body is a copy of
its function's, owner and all. So where the function's result is placed, as a `String`'s is,
the default's function took the same hidden `dz_result`, and its call passed nothing: `fn
rect(x: i32, w: i32 = noted(10)) -> String` was C that did not compile. `default_arg` now
passes the heap's placement, as every call the compiler writes itself does where nothing
placed the value. Found testing named arguments (T-0068), which leave a default out between
arguments; it was there before them, at the end of a call too.

## A checking build that never reuses memory (T-0370; 2026-12-05)

The user's idea: "on tests, never reuse memory, so we can detect use after free".
AddressSanitizer sees only memory the C heap freed, and Dazzle gives memory up without freeing
it in the places placement made fast: a region's chunks go back to the thread's pool and the
next region bumps through them again, an owner arena keeps its chunks over a reset, and a
container keeps its array after `clear` or `pop`. A value read after its region ended read
the next region's data, and `tests/run/regions` caught a wrong placement only when the reused
bytes printed wrongly.

C built under AddressSanitizer now checks, with no switch of its own: `dz_rt.h` sees
`__SANITIZE_ADDRESS__` or `__has_feature(address_sanitizer)` and defines four natives,
`static inline`, that `std` declares in `std/memory/checking.dz`: `memory_checking()`, a
constant, `memory_poison`/`memory_unpoison`, which call the sanitizer's
`__asan_poison_memory_region` and its inverse, and `memory_poisoned`, all nothing in any
other build. Every use
is `if memory_checking() { … }`, which the C compiler folds away, so the ordinary build is
the same code; the sanitizer's header is included only under the sanitizer, so MSVC and TCC
never see it. `-DDZ_CHECK_MEMORY=0` in `DZ_CFLAGS` turns the check off under the sanitizer,
which is how the tests show a report comes from it.

- `ScopeArena::is_large` answers yes for every allocation aligned to 16 or less, so each is a
  block of its own from the C heap, freed when it is freed or the region ends; a chunk, for
  the rare stricter alignment, holds one allocation and goes back to the heap, not the pool.
  `OwnerArena` does the same, takes no freed allocation back to bump through again, and
  frees its chunks at a reset; `TempArena::reset` frees all.
- `List` poisons its room past the length after every operation that shortens it, and
  unpoisons before writing there (`Extend::insert_slice` too) and before the allocator copies
  the array as it grows. `String` does the same for a long text's room past its zero, every
  edit ending in `set_len`; `Deque` for its empty slots; `HashMap` for the keys and values of
  slots with no entry. A drop frees the array poisoned, which every allocator takes: memory
  tracking's `0xDD` fill unpoisons first, and its scan of a block for pointers (`check_trusted`)
  skips poisoned words, which `elements_guard` found. Unpoisoning in the drop instead made
  `List`'s and `String`'s drops more than a free, and T-0118's placement tests caught that
  regions then ran them.
- `region_arena` prints whether the arena reuses memory, which the check stops by design, so
  `every_program_is_clean_under_sanitizers` runs it clean with the check and compares its
  output without it.

Not built: a union's old payload and a moved-from value's bytes are memory the value still
holds, copied whole wherever it goes, so poisoning them would draw a report from every good
copy. T-0371 sets out the options for the user. Nor does a build without the sanitizer fill
a container's room with `0xDD`, the task's third item: memory tracking already does it for
what regions and arenas free, and the check is meant to be run under the sanitizer.

`released_memory_is_caught_under_sanitizers` in `crates/dz/tests/run.rs` reads a region's
list after the region ends (a heap use after free), a list's element after `clear()` and a
long string's text after `truncate` (uses after poison), and builds each again with the check
off to see it run clean. CI's `sanitizers` job runs it with the rest, every `tests/run`
program now under the check.

`tools/fuzz_ties.py` builds under the sanitizers, so it checks too. Seed 3, 400 cases: of the
129 programs refused only by the ties check, 84 were flagged when run anyway, against 63 with
`-DDZ_CHECK_MEMORY=0`; 21 refusals that had looked as if they bought nothing were needed. Of
the clean ones left, those read kill memory that stays live (a map insert that did not grow, a
`swap_remove` that moved another element over the view's) or other memory. The accepted
programs drew nothing new.

## The hover says which by-value parameters stay in the call (T-0336; 2026-12-05)

T-0142 left open whether the summary of which by-value parameters stay in the call is shown
to a reader; the user's call (2026-12-02) was the hover, not the source. Hovering a function,
at its declaration or at a call, or one of its by-value parameters, where it is bound or
used, adds a section after the signature:

```text
`xs`: stays in the call; what a caller passes keeps the caller's region
```

one line per parameter that stays, and nothing for one the function keeps (returned with
`in x@home`, sent with `sends`, stored into `self`), whose clause already says where it goes,
nor for one that owns no memory, which has no region to keep.

The hover reads placement's own summary rather than working it out again:
`Staying::staying_locals` maps the summary's indices, which leave out `self`, back to the
body's parameters the way `staying_params` does, so the hover and the build cannot disagree.
It goes through `Analysis::placements`, which the editor computes the first time a hover
asks, as the `region:`/`heap:` line for an allocation already did, and says nothing with
`[build] regions = false`. A function's body is found by its declaration holding the name, so
a free function, a method and an `impl`'s method are all answered. Nothing in the language
changed.

`hover_says_which_by_value_parameters_stay_in_the_call` in `dz_lsp/tests/ide.rs` runs the
editor's path on `tests/run/regions` with one function added that returns one parameter,
sends another and drops a third: `weigh`'s `xs` is named on the function and the parameter,
at the declaration, a call and a use, and of the added function only the dropped parameter is.
VS Code shows it as the server writes it: the extension adds nothing to hover, and the server
answers in Markdown.

## `#[no_heap]` (T-0143, D-0144, r186; 2026-12-01)

The user chose `#[no_heap]` on a function, reaching into everything it calls, with no promise
that placement never moves a value back to the heap in a later release. The check is
`crates/dz_flow/src/no_heap.rs`, run by the driver after placement whenever a function is
marked, the editor and `dz check` included, which otherwise place nothing.

It reads placement's decisions rather than deciding again. Each body the marked ones reach
gets a summary: whether it allocates on the heap (a `heap: …` site, a copy placement did not
place, `Allocators::Global`, a static's allocator, C's `malloc`), which of its parameters it
allocates *through*, and which of its function-valued parameters it calls. `std`'s containers
allocate through the allocator they keep (`m_allocator`, from `#placement`), so
`List::push` allocates through `self`, and at a call the callee's parameters map to the
caller's arguments: a local placed in a region is fine, a parameter is the caller's and may be
the heap. Calls to `Allocator::alloc` are judged by where the allocator came from, so the
arenas' own `malloc` of a chunk is never reached. A trait call runs every implementation that
applies to its receiver; a `virtual` one every override. A function value is followed to what
the callers pass: `sort` hands `ord_before` to `sort_by`, which calls it, and passes; before
that was followed, `sort` was a false refusal. A path that panics, freeing, and what C and C++
do inside themselves are left out. Summaries only grow, from empty, until none changes.

A first run over everyday code found no other false refusal: `HashMap::insert`,
`String::push_str` and `+=`, `format!`, `println!`, `assert`, a method stepping its own
list. `tests/run/no_heap` runs them: 5 heap allocations in all with regions on (start-up and
the pool's first chunk), 16 with them off.

## `virtual` and `override` methods take a result placement (T-0141; 2026-12-01)

A `virtual` method returning a `String` or a `List` built its result on the heap, whoever
called it, since a base and its overrides share one C++ signature and `result_functions`
decided each body alone. Now the base that declares the method `virtual` decides for
every override, as a trait's signature does for its implementations: when its result keeps
an allocator, and it takes no allocator parameter of its own, the base, every override
(an override of an override climbs to the `virtual`) and every call take `_dz_result`.
The structs are read from their signatures, not their bodies, so a body-less `virtual`
gets the parameter in its `= 0` declaration too. Nothing in codegen changed: the
declaration, the definition and each call already asked `takes_result`, and an override's
C++ signature still matches its base's. A generic base whose result is its parameter,
`virtual fn get(&self) -> T?`, keeps an allocator at no argument, so `Named :
Holder<String>`'s `-> String?` takes none, as its base's slot does. The region check holds
each override to its result as it holds any result function: a value an override makes on
every pass of a loop and returns keeps the heap.

`a_virtual_method_and_its_overrides_take_the_bases_placement` in `dz_flow`'s placement
tests, and `tests/run/virtual_results`: through a base reference, on the derived type, with
an inherited override, `Shape::corners(self)`, a generic base and in a loop, the same output
with regions off and clean under the sanitizers. `dz placements` on it: 35 sites, 20 in a
region and the rest the result of the function they are in, where it said 19 and 8, the
sixteen virtual calls not being sites at all.

## By-value parameters placed across the program's own modules (T-0142; 2026-12-01)

`Staying`, which knows the by-value parameters that stay in the call, was trusted only for a
callee in the caller's module or in `std`, so a game split into an engine and a game lost
its regions at every call between them. It is now a summary of each module, like a `kills`
clause but inferred: `staying_params` settles the modules one at a time in dependency
order, each module's claims withdrawn against its own and those of the modules settled
before it, and `storing::storing_params` does the same for what a method stores into
`self` (`Staying::stores`). `dz_project` already numbers modules that way, the prelude's
layer first and each module after every module it depends on, a cycle being an error before
anything is placed, so `summarised_before` is `callee <= caller`: a body relies on the
summary of its own module and of any below it, and never on one of a module that depends on
it. Since a body can only call into its module or below, this is the answer settling every
module at once would give; what it adds is that a module's summary is a function of its own
bodies and its dependencies' summaries (invariant 3), the shape a placement cache per module
(T-0291) can key on. Nothing in the source says it, so nothing changed in the language.

It does not reopen D-0097's "a whole-module summary is not the answer": what leaves a home
is still declared. A method that stores what it is given into `self` must say `sends v to
self` (DZ0421), and a function that returns it must say `in`; the summary adds only what no
clause says, that a parameter stays (read, dropped, or handed to another that stays) and that
a method keeps on every call what its clause says it stores, which bounds a region in a loop
and is not needed for safety.

Nothing else had to move. The editor places the whole program when hover asks
(`Analysis::placements`), and a build compares each body's placement to choose what to
rebuild (T-0198), so a callee's body edited to keep what it was given changes its callers'
placements, and their modules are rebuilt.

The roguelike and its benchmark place what they did (290 sites, 110 in a region; 4,430 heap
allocations over 6,000 turns, 0 or 4 frames), since their game module is called with
references and its own values; no program already in the corpora changed a placement.
Settling module by module is a little cheaper: `place_with` on `roguelike_frames`, 766 M
instructions to 756 M under callgrind. `tests/run/staying_across_modules`, three modules,
places 10 of its 17 sites in a region, from 4. `Proposer::Everything` withdraws the same
claims, as `a_parameter_that_stays_in_a_call_into_another_module_takes_the_callers_region`
checks, and `dz_driver/tests/placement_across_modules.rs` holds the editor to it through an
edit of the callee's module and back.

Left open: whether the summary is shown to a reader, as a clause is (a hover on the
function, or `dz api`), is a design question for the user. (On hover, the user's call:
T-0336, above.)

## Drops skipped through a `&mut` lent, a trait method and a generic body (T-0147; 2026-12-01)

Three of T-0147's rows, each a drop T-0118 kept because it could not see where the value's
memory came from. No program can tell: a skip is taken only where the region provably frees
everything the value owns.

- **A value lent as `&mut`**, `fill(&mut xs)`. `replacing` refused any `&mut` handed on; it
  now follows a direct call to a function or a non-`virtual` method into its body, for a
  value `releasable` (so no part of it is a `List<String>` whose methods could fill it from
  elsewhere). `Drops::keeps_lent` walks every use of the `&mut` parameter there: an
  assignment to an owning part of it, `construct`, `destroy`, `move_out` or `move` on one,
  or the reference going anywhere but a call that keeps it (a `let`, a `return`, a field)
  replaces it; methods on it and reads do not; handing it on, as itself or as `&mut` of an
  owning part, is followed again, a body met again through recursion taken to keep it (a
  replacement happens in some body, and that body's walk finds it). Answers are memoised per
  body and parameter. `Whole::local` uses the same rule, so a function that builds its result
  in a local it lends (`let mut xs = List(); fill(&mut xs); return xs`) is whole.
- **A value a trait's method builds**, `c.items(n)`. `Whole::value` asked whether the callee
  was in `whole_functions`, and for a trait call that was the trait's `TraitDefaults` body,
  which is the bodiless one kept for default arguments: with no `return`, it was whole
  vacuously, and so was every call to a trait method that had a default argument, whatever
  its implementations built (on `master`, `m.make()` skipped its drop over an implementation
  returning a function value's list). Now the call is whole when the body it runs is: on a
  concrete receiver, or `T::f()` on a concrete type, the one implementation that applies;
  through a type parameter or a trait object, every implementation. An implementation that
  inherits the trait's default is not whole: `dz_mono` copies the default with the
  implementation's owner, which has no placement, so the copy builds on the heap whatever
  placement it is passed (shown by `plain.values()` in the run test, which leaked when this
  was first allowed). A `virtual` method's call is never whole, ready for T-0141.
- **A value in a generic body**, `let mut tmp = List<T>()`. `skipped_drops` asks of a local
  whose type has a parameter everything but the type, which is sound for every instance
  since a part whose type has a parameter is taken to own memory, and marks it per instance;
  `dz_cpp`'s `Emitter::skips_drop` decides it for the instance being emitted, whose body copy
  is concrete (`instance_skips_drop`: releasable, and nothing reaches inside it through a
  `&mut`). `gathered<i32>` builds its list in storage C++ never destroys; `gathered<String>`
  and `gathered<Noisy>` do not. `dz placements` prints "drop skipped in an instance whose drop
  only frees", and the hover says the same.
- **A leak found on `master`.** `fn one<T>(x: T) -> List<T> in x@home` was whole: T-0145's
  refusal of a result that is a container of owning values, in `returns_whole`, cannot see
  that `List<T>` is one. So `let names = one(s)`, with `s` a `String` from the heap, skipped
  its drop and leaked the string (56 bytes, `--track-memory`). A call that is not a
  constructor and returns such a container is now never whole, which the caller, knowing the
  instance, can see.

Left: a function value's result (its call is placed, since a function type passes the
placement on, but which function it is is not followed), and an inherited trait default,
whose copy needs the trait body's placement; T-0147 says what each needs.

Measured with callgrind, built `--release` with clang++, `master` (9f2af84) against this:
`words` 63,157,128 to 63,157,121 instructions, `expr` 61,083,692 and `astar` 24,528,055
unchanged, `roguelike_frames` (2,000 turns, 4 frames) 1,938,083,941 to 1,938,083,955. The same
checksums, and `dz placements` counts the same skipped drops in each program's own code (2,
2, 4, 70): none of them lends a region value as `&mut`, calls a trait method for one, or
keeps one in a generic body of its own. The rows are for programs written that way.

`a_drop_is_skipped_through_calls_traits_and_generic_bodies` in `dz_flow`'s placement tests,
`tests/run/region_skipped_drops` (run tracked, with regions off, and under the sanitizers),
and `a_generic_body_skips_a_drop_per_instance`, which reads each instance's C++.

## Placement in half the instructions, every decision the same (T-0291; 2026-12-01)

At 100 modules (`tools/bench_scale.py`), a rebuild after a one-line change to the leaf
module spent 68% of Dazzle's front end in placement, which runs over every body because a
build compares every body's decisions to choose which modules to finish (T-0198).
Callgrind, placement alone on `dz placements`: 3,611 M instructions, 2,336 M of them the
region check (`analyse_regions`) and 587 M skipped drops. Five answers were worked out again
and again:

- **A call's `kills` paths, in the tie walk** (`Analysis::invoke`): every kill was tried
  against every input through every path, normalising the path each time: normalising ran
  131,000 times for 1,550 M instructions, and 39,000 times for 345 M once the paths are
  normalised once per call. The ownership check runs the same walk, so it gains as much.
- **`Drops`' answers by type** were a list searched from the front, two thirds of skipped
  drops at 100 modules' thousands of types. They are filed by a hash of the type's outline
  now (`release::outline`), with the order `Memo::answer` goes back to kept.
- **Per local, the body over again**: `replacing` (skipped drops) built a map of every
  expression's parent for each local it asked about, `storing::keeps` one for each
  container, and the proposer scanned every expression for a local's uses in
  `escape_of_all` and `lets_go`. Each is made once per body now (`release::Shape`, a shared
  `storing::Walk`, `Cx::uses`).
- **The proposer's maps by id** (`Cx::up`, `expr_block`, `stmt_block`, `blocks`) are lists
  the id indexes (`ById`), since nearly every node has an entry: two thirds of what making
  them cost was hashing.
- **The `Rc` types an argument reaches** (`handles_reached`) walked the type's fields at
  every call; they are kept with the type table per instance (`KnownHandles`), as T-0207's
  rewrites are.

| 100 modules, instructions | before | after |
|---|---|---|
| placement (`dz placements`) | 3,611 M | 1,590 M |
| leaf rebuild: placement | 3,711 M | 1,740 M |
| leaf rebuild: front end (`analyse_selecting`) | 5,450 M | 3,451 M |
| leaf rebuild: the whole `dz build` | 6,064 M | 4,067 M |
| clean build: placement | 3,714 M | 1,734 M |
| clean build: ownership | 6,406 M | 3,507 M |
| clean build: front end | 13,078 M | 8,205 M |
| clean build: the whole `dz build` (C++ compiler aside) | 23,510 M | 18,660 M |

On three cores, `--timings` put placement in the rebuild at 300 ms before and 170 after.
`dz placements`, and every body's fingerprint (`BodyPlacement::fingerprint`, `std`'s
included), are the same before and after on all 147 projects of `tests/run/`, `examples/`,
`tests/bench_programs/` and the 100-module program.

What is left is placement's own share: half of a rebuild's front end, the type check
(1,060 M) the next largest. Placing only the modules an edit reaches is the user's call
(T-0291): it replaces the comparison T-0198 makes of every body's decisions.

## A list in a region growing fourfold, measured and dropped (T-0201; 2026-12-02)

D-0097's frame loop, rebuilt for the measurement (each pass builds an event list, a draw
list and a list of paths in the pass's region, and the systems lent them push values they
build there: 16 events with long messages, 8 paths of 12 points, a rect and a short label
per unit for 64 units, two HUD lines), ran 5% more instructions than the same loop with the
three lists reserved up front. The task blamed the moves: a list whose buffer is not the
region's last allocation is copied to a fresh block on every growth, the old one left in
the region. Counted, the moves were small. The draw list's labels fit in a `String`, so it
grew in place until the HUD's first line landed after it at 128 commands; events and paths
moved on every growth, but at 2 to 16 elements. What cost was the growths themselves: 47 a
frame, 32 of them the paths' own buffers, each about 110 instructions through `push`,
`move_to` and the allocator's `realloc`.

So the fix is the task's second option. **In a region, a `List` past four elements grows
fourfold** while its array stays under `SCOPE_LARGE`, and doubles as before otherwise
(`List::grow_to`, asking `Allocator::scoped`). Lists of up to four, such as a JSON object's
members, hold no more than on the heap; a large array is the heap's at its exact size and
still doubles; what a list reserves past its length in a region is given back with it.
Spec §14.4's "it doubles when it grows" says so now.

Callgrind instructions, `--release`, regions on, against 9f2af84 (clang++ / g++):

| Program | Before | After |
|---|---:|---:|
| the frame loop, 20,000 frames | 1,037.4 M / 1,171.5 M | **977.9 M / 1,141.2 M** (−5.7% / −2.6%) |
| `words` (quick) | 63.2 M / 63.1 M | 63.2 M / 63.0 M |
| `expr` (quick) | 61.1 M / 56.9 M | 61.1 M / 57.1 M |
| `astar` (quick) | 24.5 M / 27.0 M | 24.6 M / 27.0 M |
| `roguelike_frames`, 2,000 turns of 4 frames | 1,938.1 M / 2,371.3 M | 1,932.0 M / 2,371.7 M |
| `frame` (owner arena, quick) | 103.3 M / 119.2 M | 104.1 M / 119.3 M |

The loop on the heap is 1,263.9 M / 1,551.9 M, and with the lists reserved by hand 988.4 M
/ 1,114.6 M. `json`'s peak, the case T-0225 shrank, is unchanged: 163.5 MiB with either
compiler, against 162.8 / 165.0 before and 163.9 on the heap. `bench_regions.py`: every
peak within 10% of the heap's, the loop rule flat. `frame`'s trails are in an owner arena,
also `scoped`, and grow 4 to 16 where they grew to 8: 0.8% more with clang.

The other options, built and measured on the same loop:

- **A growth area at the chunk's other end**, the task's first option: a block that outgrows
  its place with something after it moves below `m_cap` with room above it (half the
  chunk's free space, up to `SCOPE_LARGE`, the room's end kept in the chunk header's spare
  word, so an unused region costs what it did) and grows in place there. 1,032.9 M /
  1,173.3 M: the moves it saves were small, and `roguelike_frames` ran 0.3% more with g++.
  Splitting `realloc` so its in-place case is small let clang inline it, 1,002.3 M, but
  moved inlining elsewhere: `words` +4.8% with g++, `expr` +1.5%.
- **Fourfold from the first growth**: 1,008.9 M / 1,148.6 M, `json` 169.6 / 170.3 MiB (+4%).
  **Eightfold**: 985.2 M / 1,130.5 M, `json` 178.6 / 179.3 MiB (+9%), every short list
  holding sixteen. Starting at four keeps the short lists and loses nothing on the loop,
  where clang even does better than with fourfold from two.
- **The compiler sizing it** was not built: the pushes are in callees lent the list
  (`combat`, `render`), whose loop lengths placement does not see where the list is made.

`tests/run/region_arena`'s `interleaved` grows lists of strings built
between their growths, one list and two in turn, past the size where fourfold stops.
Writing the growth-area tests found T-0337: `&mut p[i]` of a raw pointer passed straight as
a pointer argument emits the element, not its address.

**Dropped, the user's call.** Fourfold only in a region let `capacity()` tell where a list
was placed, against §14.6; fourfold everywhere, measured with regions off at full size,
took `json` from 165 to 219 MiB at its peak (+33%: its tree's lists are the heap's), with
`words` 30.8 to 29.2, `expr` unchanged, `generics` 20.6 to 20.0, every output the same.
`List` doubles, as before; `tests/run/region_arena`'s `interleaved` stays.

## An unused region costs a test, not two (T-0315; 2026-12-01)

After T-0334 put a block's temporaries in its region, g++'s regions build of
`roguelike_frames` ran 2.5% more instructions than its heap build: `glyph`'s region, which
a one-character string never uses, cost seven instructions to set up and, when it ended, a
test of `m_chunk` and a jump to code that moved four registers back before testing
`m_large`. `ScopeArena` now lists its large blocks from its current chunk's header and
takes a chunk before its first large block, so it holds a chunk whenever it holds anything,
and its drop tests `m_chunk` alone. Callgrind, 2,000 turns of 4 frames: clang++ 1,957 M to
1,938 M (heap 2,120 M), g++ 2,393 M to 2,371 M (heap 2,335 M). `astar` and `words` the
same, `expr` 1.7% fewer; every peak within 10% of the heap's and the loop flat. What is
left is three stores, the vtable pointer and the fields a Dazzle value must initialise.

## The path search sizes its list once: a large region block per search, gone (2026-12-01)

After T-0334, two thirds of the roguelike benchmark's heap allocations were region memory:
`first_step_to`, the autopilot's path search, pushed -1 once per cell into an empty
`List<i32>`, and doubling took 72 × 32 cells, 9 KiB, to a 16 KiB array, which is
`SCOPE_LARGE`: a block the region takes from the heap and gives back on every search. The
allocator stays as T-0117 left it, since pooling large blocks bought speed only with a third
more peak memory, and `malloc` and `free` together were 0.4% of the benchmark's
instructions. The search now calls `reserve` first, so the list is 9 KiB in the region's
chunk and is never copied as it grows: 13,136 heap allocations over 6,000 turns to 4,430,
2,406 M instructions to 2,386 M (−0.85%), the same checksum. `world.dz` builds two lists
of every cell the same way, only when a level is built.

## `out += format!(…)` keeps the region: `std`'s parameters that stay, through a trait (2026-12-01)

After T-0334, the roguelike still had 32 sites `dz placements` called "heap: passed to
`out.add_assign`", all `out += format!(…)` in `describe.dz`. `String`'s
`AddAssign<String>` only reads what it is given, but `Staying`, which knows the by-value
parameters that stay in the call, missed it twice: it inferred only free functions and
plain methods, never an implementation's method, and the call is to the trait
(`TraitDefaults`); and `stays` trusted it only within the callee's module, though
`stores` already trusted `std` from anywhere, `std` being fixed and analysed with every
program. Now implementations' methods are inferred, a trait call on a concrete receiver is
answered for the one implementation that applies and takes the argument as the type it is
given (`staying_owner`; none for a generic receiver or parameter), and `std` is trusted
from any module. Exporting the summary for the program's own modules is still T-0142.

The roguelike places 110 of its 290 sites in a region, from 78. The benchmark's count does
not move (13,136 allocations over 6,000 turns), since it never calls `describe`. A loop
doing `out += format!(…)` three million times stays at 11.4 MiB and 5 heap allocations.
`appended` in `a_temporary_and_a_block_value_go_where_their_scope_puts_them` and in
`tests/run/region_temporaries`.

## Temporaries and block values in their scope's region (T-0334; 2026-12-01)

The roguelike's frame allocated on the heap again, 2.2 a frame over 6,000 turns, where
T-0312 had measured none: `Item::label`'s `name.clone()`, called in `draw_panel`'s
`format!`. Three rules of the proposer sent it there, none a wrong placement.

- **A temporary**, a value no `let` keeps and its statement drops (`t.label()` read by
  `format!`), kept the heap. It now goes in the region of the block it is made in, which
  holds it until the block ends rather than the statement; in a loop that is the pass's
  region, so a pass's temporaries die with it. A `while` condition runs on every pass but
  outside the pass's block, so what it makes still keeps the heap, and says so.
- **A block's value**, the last statement of a `switch`, `if`, `or` or plain block whose
  value is used, counted as leaving its block. `valued_by` now follows it out to the
  expression it is the value of, as `holder` follows a struct literal's field, so
  `let line = switch k { … }` places each arm's value where the `let` would have. An arm's
  value is made on that arm's path only, so it never counts as stored as surely as an
  argument: one pushed on every pass of a loop keeps the heap.
- **A copy as a block's value** (`default { name.clone() }`, `label`'s case) was not a site
  at all, since a copy is one only where it is taken by value. It is now, where the
  `switch` it is the value of is taken by value; the region check's walk passes an
  expression statement's value as a copy, which it is wherever it stands.

`roguelike_frames`, clang++ `--release`, valgrind's total heap allocations over 6,000 turns:

| Frames a turn | Before | After |
|---|---|---|
| 0 | 14,735 | 13,136 |
| 4 | 67,672 | 13,136 |

So a frame, the title and game-over replay included, allocates nothing on the heap again,
and the turns themselves 11% fewer times. Instructions, 2,000 turns of 4 frames: 1,964 M
before, 1,962 M after.
The checksum is the same with `DZ_REGIONS=0`. The loop rule holds (`bench_regions.py`).
`a_temporary_and_a_block_value_go_where_their_scope_puts_them` in `dz_flow`'s placement
tests pins each rule, and `tests/run/region_temporaries` runs them, with regions on and
off, tracked and under the sanitizers as every `tests/run` program is.

## A `let` returned from its own block in a loop is made once (T-0138; 2026-11-30)

The roguelike's sim met a disagreement of T-0309's kind: `let mut out = format!(…)` inside
a `for`, grown by an inner loop and returned from the same block. The proposer places every
returned value where the caller keeps the result; the region check accepted one made inside
a loop only as `return`'s own operand. The pass that makes such a `let` always returns it
when no `break` or `continue` is written between, so it is made at most once too:
`let_returned_at_once` in `ties/body.rs`, which finds one between them by span, an inner
loop's included. `found_once` and `found_unless` in `dz_flow/tests/placement.rs` are the
pair; `found`, whose `return` is in an `if` below its `let`, is refused as before.

## Release gaps closed, and the run at 0c9e34a (2026-11-29)

ThinLTO left `HashMap`'s `insert`, `get` and `get_or_insert`, `BinaryHeap`'s `pop` and
`Formatter`'s `begin_arg` as calls that full LTO inlined: `astar` ran 15% more instructions
and `frame` 10%. Marked `#[inline]`, `astar` goes 346 to 314 ms and `frame` 227 to 203.
ThinLTO linked with `mold` loaded libstdc++, decided from the bitcode before optimisation;
the system linker relinks as fast and does not.

Not changed: `nbody` and the ray tracer run as many instructions as their C++ halves, so what
is left there is layout; the ECS with clang against Rust's index loops is the checks on the
references a query builds.

## An optional of an owning type was plain data (T-0293, 2026-11-29)

`TypeTable::needs_drop` and `trivially_copyable` had no arm for `Ty::Optional`, so a `T?`
answered as an integer whatever `T` was: a heap `List<String?>` never dropped its strings,
`extend` copied them byte by byte into a double free, and a struct with such a field did not
compile. Region placement hid the leak, freeing the region whole. In 0.1 and 0.2 as well. The
other predicate that recurses through tuples and arrays and skips optionals,
`holds_reference`, does so on purpose. `tests/run/optional_owned`.

## The parser benchmark's token as a tagged union (2026-11-29)

The user: Dazzle has tagged unions as Rust has, so the benchmark uses one. `expr`'s `Token`
is a union in Dazzle and a `std::variant` in C++, as Rust's is an enum, all 24 bytes where the
Dazzle and C++ structs were 32. Output is the same. Peak memory: Dazzle 109 to 88 MiB
(clang), C++ 150 to 122, Rust 84. Run time: Dazzle 115 ms, C++ 126, Rust 122. Not yet
recorded in `RESULTS.md`, which waits for a full run.

## The front end at scale, the ECS's compare, and release builds (2026-11-29)

**Front end, 100 modules: 2.29 to 1.80 s**, output byte for byte on 141 projects.
- What each type's ties rewrite, and whether its copy can be placed, are kept with the
  finished type table (`TypeTable::kept`): placement 317 to 218 ms, ownership 478 to 332.
- `thin_impl` looked `Allocator` up by name for every implementation, and `Mono::instance`
  hashed a module for every candidate: C++ emission 920 to 690 ms.

Placement still runs for the whole program after an edit (T-0291): limiting it to the
modules an edit reaches would replace the comparison of every body's placement that the
incremental build trusts.

**The ECS.** Counted instruction by instruction, the inner loop of `separate` spent seven on
comparing two `Entity`s, which clang packs into a vector register, six on the bounds checks
of the references `get` builds, nine on the probe's, and six on `valid` and `advance`. An
`eq` that compares every field of a struct of one integer, `bool` or `char` type is now one
`memcmp` (`Emitter::compares_whole`, `tests/run/whole_compare`): 1,079 to 970 million
instructions. With g++ the program ran 132 ms and now 110, under Rust's index loops (113);
with clang it is 131 either way. The checks in `get` are 13% of the instructions and stay:
nothing proves the row is inside the values. Moving `seek`'s `scan_first` test out of its loop
by hand made it worse.

**Release builds of large projects were slow** because clang's `-flto=auto` is full LTO
(`tests/bench_programs/SCALE.md`). The user chose ThinLTO for `--release` with clang and full
LTO for `--shipping` (T-0292). At 100 modules: from clean 37.8 to 18.0 s, a one-module change
27.2 to 1.4 s (3.2 s the first time after a clean build, which precompiles the module's
header; 6.1 s for the module everything imports). Run time against full LTO: `astar` 7% and
`frame` 9% slower, the ray tracer 5% and the ECS 6% faster (the ECS with the compare above),
the others within 2%. The cache is `build/obj/dz/thinlto`. An import limit above clang's 100
narrowed the gap and lost the fast relink.

## libstdc++ gone from the last two programs, and build times against Rust (2026-11-29)

The two places that still loaded libstdc++ no longer do, and every benchmark binary needs
only `libc`:

- **`operator delete`.** A virtual destructor has a second form that also frees, through
  `operator delete`. Nothing Dazzle writes calls it, so the first polymorphic struct of a
  chain now declares an empty class-specific one. The ECS: 3.6 to 1.5 MiB.
- **A guard on a `const`.** `str` is made from a `const char*` by a cast, which C++ cannot
  evaluate while compiling, so clang built a `const [6]&str` when the program started, behind
  `__cxa_guard_acquire`. A `str` literal in a `const` or a `static` now points at a
  `constexpr uint8_t` array. The frame loop with clang: 4.5 to 2.6 MiB. This also fixed a
  compiler bug: a `const` struct holding text was declared `constexpr` and rejected by C++
  (`DZ0803`). One with a tagged union still is (T-0290).

Peak memory is now at or under Rust's on every program but `expr`, whose difference is the
program's design: its Rust token is an enum of 24 bytes, its Dazzle and C++ ones a struct of
32.

**The ECS with clang** is back to 131 ms from 145, so the 9% of the entry below went with
libstdc++ or with the layout it changed; not separated.

**The ECS against Rust's index loops** (`disjoint`) is all in `separate`: about 50
instructions a pass of its inner loop against Rust's 34. Seen in the assembly: the query
tests which storage it walks on every row; the lists' headers are reloaded each pass, since a
write through `&mut` may alias anything; and clang compiles the program's two-field `Eq` to a
SIMD compare where Rust's derive is one 64-bit compare. Building with `-fstrict-aliasing`, as
an experiment, took 4% of the instructions, so aliasing is a small part. Left as it is.

**Rust's build times** are measured as the other two are (`tools/bench_programs.py`): debug
and release, from clean and after a one-line change. In release Dazzle is faster on every
program (0.36-1.30 s from clean against 1.37-1.68 s), in debug Rust is (after a one-line
change, 0.08 s against 0.15-0.35 s).

**At scale** `tools/bench_scale.py` has two Rust versions, a crate per module and one crate.
At 100 modules, debug, clang: from clean Dazzle 8.2 s, C++ 5.2, Rust 4.8 and 2.8; a leaf
module changed 0.90, 1.09, 0.22 and 0.59; the root changed 0.89, 0.98, 2.86 and 0.60. What
is left on Dazzle's side of an edit is mostly its front end, 0.65 s, with placement 316 ms
of it.

## Memory against Rust: `realloc`, libstdc++, and a parallel benchmark (2026-11-28)

With Rust halves for every program, Rust used less memory on six of eight. Two causes were
Dazzle's:

- **Large growth held both blocks.** Neither the heap nor a region's large blocks ever
  called C's `realloc`: they allocated, copied and freed. `realloc` grows a large block by
  moving its pages, so only one is resident. Both use it now, except under memory tracking,
  which moves every block to poison the old one (T-0131). `expr`'s 2.95 million tokens:
  140 to 110 MiB, and 126 to 118 ms. `tests/run/large_growth` grows three lists in one
  region turn and turn about, so a block moves with neighbours in the region's list on both
  sides.
- **libstdc++ for one symbol.** Thread statics registered through `__cxa_thread_atexit`.
  The runtime calls glibc's `__cxa_thread_atexit_impl` itself, which, unlike a pthread key,
  runs on the main thread too, and the link ends with `-Wl,--as-needed` on Linux. A hello
  world: 3.4 to 1.2 MiB, `libc` alone.

What is left of `expr`'s gap is its Rust half's 24-byte token against 32 here and in C++.
`nbody` joined the suite, the one that runs on every core.

**ECS ran 9% slower with clang** (132 to 145 ms, measured alternately). It executes the
same instructions, to 1 in 2.7 million, and makes almost no reallocations; the build without
the `std` change is as fast as before, and limiting `realloc` to blocks past 128 KiB did not
help. So it is where the code and data land, not more work; not broken down further, with
`perf` locked on the measuring machine.

**libstdc++ is still loaded** where a program needs it otherwise: `operator delete`, which a
`virtual` struct's destructor names (the ECS), and a guard for a dynamically initialised
static (`frame` with clang).

## 2026-11-18: `frame`, the program owner arenas need

T-0120 had waited for a program with a container of owning values emptied every frame:
everything in `examples/` and the benchmarks held plain data. `tests/bench_programs/frame`
is one, as a whole-program benchmark pair with a C++ half: a renderer's private
`List<Command>` emptied by `begin` and refilled with about 5,000 commands a frame, each
owning a formatted `String` and a `List<Point>`. Writing it needed a tie on `Renderer`
(`tie @commands = m_commands@items, m_commands[*]`) for its `kills` clauses, as the
diagnostic's help said.

`dz placements` puts both on the heap, "stored in `renderer` on every pass of a loop". Its
timings, and those of the same program patched by hand to build them in an arena the
renderer owns, were left to the user's Linux machine; T-0120 has the method.

## 2026-11-18: what an owner arena would gain, measured

On the Linux machine, `frame` is 1.04× its C++ half on clang++ and 1.19× on g++ as
generated. Patched by hand so the label and trail are built in one `ScopeArena`, dropped and
made again when the renderer's list is cleared, it is 0.74× and 0.95×: 0.71× and 0.80× the
time of the heap build, and 0.76× and 0.77× its instructions, at the same peak memory.
Skipping the drops too (T-0118's rule) is a further 4–6%. So the allocator is the gain and
skipped drops the smaller step after it. The table, and how the patched builds were made
with `dz build --release`'s own commands, are in T-0120.

## 2026-11-18: owner arenas, built for `frame`'s case (T-0120)

The user described what they expected the compiler to do: place the label and trail in the
loop's region, then, seeing they move into the renderer, directly in the commands' region,
which lives where the renderer does; on any path, since an `if` may move a value on only
one branch. The general questions (many small owners, sizing, a region shared by several
containers) wait until a program needs them.

Built that way. `dz_flow/src/arenas.rs` finds the fields that keep an arena: a private
`List` of owning values that its struct's own bodies only read, `push` and `clear`. The
proposer places a value stored into such an owner, a local of the caller's, in its arena,
unless the owner is used between building the value and storing it, or lent `&mut`, either
of which could reset the arena under it; the region check is told each arena site's
container and lets the value go nowhere else. `std`'s new `OwnerArena` lives in memory from
the owner's allocator and keeps its chunks on reset. In C++ it is a hidden `ArenaSlot`
member before the field, made on first use, reset after `clear()`, moved with the field.

`frame` went from 1.04× and 1.19× its C++ half to **0.76× and 0.96×** (clang++, g++), at
the same peak memory: within 2–3% of the hand patch, so reading the arena at run time costs
little. A caller in another module, other containers, locals and skipped drops on reset are
left for when a program needs them (T-0120 lists them).

One thing seen on the way, not changed: a struct local whose function returns one of its
plain fields (`return r.drawn`) keeps the heap, "outlives `…`", at HEAD as now, where the
same struct in `main` gets the region.

## 2026-11-29: the roguelike's frame loop, measured (T-0312)

The first real program's frame loop, as T-0139 and T-0138 asked. `tests/bench_programs/
roguelike_frames` is the window of `examples/roguelike` without the window: the autopilot
plays, and each turn the panel's and the map's strings are built `frames` times into a
checksum. It is Dazzle only and `tools/bench_regions.py` measures it, which now makes a
copied program's `path` dependencies absolute, so `rogue` is found from its work folder.

With regions on, a frame makes **no heap allocation**, against 4.85 a frame on the heap
only; the turns make 93% fewer (63,463 to 4,349 over 2,000). Peak memory is the same, under
2 MiB. clang++ runs 9.5% fewer instructions; g++ runs 1.2% more, because every glyph opens a
region that its one-character `String`, inline since T-0156, never uses, and setting it up
and testing it at the end cost about 19 instructions a glyph where g++ inlines it. That is
T-0315. Making the destructor's test `#[inline]` changed nothing: release builds link with
LTO, so it was inlined already. T-0139's frame region has nothing to remove here. The game
is also clean under ASan and UBSan, regions on and off. The numbers are in T-0312.

## 2026-11-29: a jump out of a call abandons what the call held (T-0318)

The region check refused a region the proposer gave: `n.push(x or return 0)` leaves the
block while the receiver `&mut n` is held as an operand of the unfinished call, and
`region_end` counted every held value as outliving the region. A region's block now records
how many values were held as it began (`Regions::active_held`), and a jump out of it counts
only those. Found by the roguelike's `replay.dz` through
`the_region_check_refuses_nothing_the_proposer_places_in_the_corpus`.

## 2026-12-05: json's tree in its caller's region, and a region reuses outgrown blocks (T-0398)

Counting heap allocations while each benchmark runs (valgrind's DHAT) showed where the
heap is still used, which counting sites (`dz placements`) does not: the roguelike makes
about one a turn (19,636 over 20,000 turns, log messages and new levels), `ecs` 166 in its
whole run, and `json` 697,000, every one a list of an object's members. The parser returns
each list inside the value, `return Json::Object{ members: members }`, and `storing::keeps`
took that move as one that may let the elements go, so a value made on every pass of the
loop could not go where the caller keeps the result, and each nested value is built where
its caller keeps it, so the whole tree followed. A move of the whole container into what
the body returns, through literals, tuples and moves, now keeps every element, as `return
members` did; the proposer and the region check share the rule, so they still agree.

In a region the tree is 20% faster and 19% bigger: a list that doubles where it cannot grow
in place, because its children were built after it, left each old array in the region
until it ended. A region now keeps a small block given back out of order on a free list by
size class (a table of 14 lists, made in the region the first time, linked from the current
chunk's header), and `realloc` takes from it before bumping. `alloc` is unchanged, so a
value built and never grown costs what it did. The checking build and memory tracking turn
reuse off, so a freed block is never handed out again there. `tests/run/region_reuse` pins
it by summing everything back.

Each benchmark, built both ways on the same day (clang, median of five): `json` 188.7 to
152.8 ms at the same peak, 162.0 to 161.5 MiB; `ecs` 126.3 to 124.6 ms; the rest within 1%,
`generics` 1 MiB more at its peak. Rewriting json's `object` so each member is pushed
straight from a call would place the last of it, for 145.7 ms and 172.1 MiB: a `let` and an
`or return` between a value and its `push` still keep the heap, though leaving the loop
there drops one value at most. That is left for the user's call, in T-0398.

**The user took it (same day), after seeing every benchmark.** `stored_after_let` now
finds a `let`'s value moved into the call as part of a literal it is given,
`push(Member{ key: key, value: v })`, as surely as `push(v)`: an `or return` between them
already counted as sure, since it leaves the loop, and a `continue` still does not.
Every benchmark in three builds, the same day (clang, median of nine, callgrind):

| program | time: before, landed, with the step | instructions | peak MiB |
|---|---|---|---|
| json | 186.9, 152.7, 143.8 ms (-23.1%) | 1882M, 1784M, 1706M (-9.3%) | 162.3, 162.2, 170.7 |
| roguelike_frames | 1321.5, 1323.4, 1340.0 ms | 22700M, 22712M, 22712M | 12.3 throughout |
| frame | 193.5, 192.8, 192.8 ms | 2792M, 2792M, 2801M (+0.3%) | 12.7 throughout |
| generics | 482.3, 480.0, 481.0 ms | 3753M throughout | 20.9, 21.7, 21.2 |
| astar, words, expr, nbody, raytrace, ecs | within 1% | the same | the same |

The step's 8.5 MiB is outgrown member lists the block reuse does not catch; json is still
under C++'s peak in the last recorded run (165-181 MiB).

## A field's default built where its struct is (T-0398, 2026-12-05)

`ecs` made all 166 of its heap allocations through field defaults: `World`'s and
`Storage<T>`'s lists are `= List<u32>()`, and a default was compiled as a function of its
own that took no placement, so a `World()` in a region still built its lists on the heap.
§14.6 already said a value's owned parts live where the value lives; the defaults now do
too. A default that builds something (a call or a literal) into a field that keeps an
allocator takes its struct's placement, as a constructor does; `from: ^mut Allocator =
null` builds nothing and takes none. A constructor that takes a placement starts from
`dz_default__T__in(dz_result)`, which hands it to each such default, and a literal that
leaves such a field out, `m_storages.insert(Storage<T>{})`, is a site of its own, placed
like a call: the proposer gives it a region, a home or the caller's placement, and the
region check follows it as it follows a call's result. A default that is itself a literal
with defaults, `inner: Bin = Bin{}`, passes the placement on.

A literal that leaves an owning field out is still not "built whole" for skipping its drop,
so its drop runs and frees into the region: safe, and a small cost left for later.
`tests/run/region_defaults` covers each case; `a_fields_default_is_built_where_its_struct_is_placed`
pins the proposer and the check.

Every benchmark before and after, the same day (clang, median of ten, callgrind, DHAT):

| program | time (ms) | instructions | peak MiB | heap blocks |
|---|---|---|---|---|
| ecs | 126.0 → 124.5 (-1.2%) | 3397M, the same | 12.7, the same | **166 → 5** |
| generics | 480.0 → 479.6 | 3753M → 3751M | 21.2 → 21.3 | **113 → 65** |
| roguelike_frames, astar, words, expr, nbody, frame, raytrace, json | within 0.4% | the same | the same | the same |

`ecs`'s five are the region chunks and the output buffer.

## A value at its default runs its constructor, and is placed (r206, T-0398, 2026-12-05)

The heap-block counts above were mostly region memory, since a region takes its chunks
from `malloc`. Split by what asked for each block, three benchmarks still used the heap,
and two of them (`frame`'s `m_commands: List<Command>`, a field with no `= …`, and
`raytrace`'s `let mut pixels: List<u8>`) through no site at all: a value at its default
was `dz_default__T()`, whose `m_allocator` is `Allocators::Global`, and `dz placements`
never listed it. D-0115 says such a value is built through the constructor callable with
no arguments, but the backend ran one only when it had no parameters (List's are all
defaulted) and never for a field. The user's call: run it, as written.

The checker now writes the value out. `let x: T` with no value gets `T()` as its value,
a call of that constructor with its parameters at their defaults, and a field left
without `= …` gets a default body of the same call, as if it had been written. A struct
with no constructors that has a field of a struct's type is `T{}`, a literal leaving
every field out, so its fields' defaults are placed with it. One of numbers and pointers
keeps `dz_default__T()`. Placement, the region check and the backend needed nothing new
beyond reading the checker's default bodies as they read written ones.

Every benchmark before and after, the same day (clang, median of ten, callgrind, DHAT,
blocks split by what asked for them):

| program | heap blocks, before → after | time | instructions |
|---|---|---|---|
| frame | 14 (1.1 MiB) → **0** | 193.4 → 193.8 ms | 2801M, the same |
| raytrace | 4 (1.5 MiB) → **0** | 475.9 → 476.0 ms | 5697M → 5696M |
| roguelike_frames | 19,630 (7.5 MiB) → 14,823 (5.4 MiB) | 1318.1 → 1318.0 ms | 22712M → 22713M |
| json | 29,174 → 29,164 (0.9 MiB) | 144.7 → 144.3 ms | 1706M, the same |
| astar, words, expr, nbody, generics, ecs | none before | within 0.4% (nbody 1.8%, same instructions) | the same |

What is left on the heap: the roguelike's `World`, replaced on a new game, and what it
keeps (reason 1 of T-0398, the pair of regions measured as not worth it), and json's
`name = text_of(…)` on every pass of a loop (reason 5, the user's call).

## A drop skipped through a function value or an inherited default (T-0340; 2026-12-06)

The two cases T-0147 left. A call through a function value now skips its drop when every
function the program takes as a value, in any body, `std`'s included, whose result may be
the call's (the same type, or either with a type parameter) builds whole. Nothing else makes a
function value: no cast gives a function type, reflection hands out none, and an imported C
function's result owns nothing. A closure is never taken as whole, and neither is a call
through a fallible function type, whose `__as_fallible` stand-in is not followed.

A trait default an implementation inherits was emitted as a copy owned by `ImplMethod`, which
had no placement, so it built everything on the heap. The copy now gets the trait body's
placement (`Placements::inherit_defaults`): the same expression ids, and the body was placed
with `Self` unknown, as a generic body is placed once for every instance. One thing differs
from a generic body. In a default's body a `Self` value is typed as the trait, which
`needs_drop` says owns nothing, so a default returning `Labelled<Self>{ …, v: self.clone() }`
looked whole while its copy cloned a `String` onto the heap. Such a body is not followed
(`holds_self`). Both guards and the function-value rule are mutation-checked by the placement
test.

## Placement only for the modules an edit changed (T-0291; 2026-12-06)

The user's option (b) of 2026-12-02. A rebuild places the bodies of the modules whose sources
changed, and every generic body (`dz_mono::is_template`), instead of every body in the program,
as long as every module's interface is the one its record holds; a missing record, a changed
interface, or `#[no_heap]` anywhere places everything, as before.

What placing one body reads of another body, rather than of its signature, is a short list,
and it is now written down as each module's *answers* (`release::answers`): whether each of
its functions builds its result whole, whether each keeps what it is lent through each
parameter, and, for each of its types, whether its drop only frees and whether its methods
leave its fields alone. Some of what placement works out is one fixed point over the whole
program, and that is the *shared* answers (`release::shared_answers`): which parameters stay
in the call or are stored, every function's result placement, the owner arenas, which types
add to a list, and the functions taken as values. A module's record keeps the hash of its
answers, the shared hash, and the list of its functions that build whole, by id.

A build then places the changed modules' bodies with `whole_functions` seeded from those lists
for every function not placed (`Partly`), and compares. If every placed module answers as its
record says, and the shared answers are the same, the build keeps what it placed; otherwise it
places every body and chooses its modules again, as before T-0291. Why this is enough: a body
not placed reads only answers, and each answer it reads is either from a module not placed,
the same as last time by induction over the edits that wrote the records, or from a placed one,
compared. `whole_functions` is a greatest fixed point, and a seed taken from the last build's
answer only restricts it, so the placed bodies' answers come out as a full placement's would
whenever the comparison passes. Ids in the lists are `BodyOwner`s, which a program with the
same interfaces numbers the same, so a build that placed everything rewrites every record.

`DZ_INCREMENTAL=verify` also places every body and fails the build if a module not placed
would have been placed differently. Four edit scenarios change an answer from a root module's
body: a function stops building its result whole, one stops keeping what it is lent, a method
starts replacing a field, a parameter stops staying in the call. Each is mutation-checked:
leaving out the answers comparison, the lent answers, the whole answers or the shared answers
makes one fail. The type answers are not caught alone: every method that changes one also
changes a lent answer, so they are kept as the cheaper statement of what is read.

At 100 modules (`bench_scale.py`, release), a one-line edit to a leaf module:

| | before | after |
|---|---|---|
| placement | 160 ms | 37.5 ms |
| the rebuild | 780 ms | 642 ms |

An edit to the root module places in 37 ms too. What placement still costs is the generic
bodies, placed every build, and the answers of the changed modules.

## DZ0909 and DZ0573 say the base may say `kills self` (T-0373; 2026-12-07)

The user chose no expansion of named ties before an override's or an implementation's clauses
are compared (2026-12-05): a base whose overrides need room says `kills self` (D-0135).
What was left is the help. When a `kills` is refused and all it kills is in `self`, the help
says the base may say `kills self`; where either side names a struct's own tie, `self@things`,
it says a clause is matched as written, so the tie is spelt as the base spells it.
`tests/errors/override_kills_tie_spelt_differently.dz` is that case, still refused.
## `take` and `replace` take what they hand back out of the block's region (T-0392; 2026-12-07)

A use-after-free in safe code, found by the undefined-behaviour probes: `names.push(take(&mut
tmp))` in an inner block left `tmp`'s string in the block's region, and the list read it after
the block had released it. The same with `replace`, with `take` on a `Box`'s value through
`if let &mut v = b`, and on a union's payload through `case Name(&mut n)`. A function of the
program's own doing the same was placed right, but only because placement looked for a call
that *may build* in the local (`built_and_left`'s `built`), and `std`'s functions are not the
program's.

Now the signature decides: `taken_args` reads which arguments lent by reference a call hands
back `in` their home, and when its result moves on, the local the argument reaches goes where
a region cannot follow ("taken out by `take` and moved on"). `lent_root` follows the place
through fields and through the references `if let`, `case` and `let r = &mut x` bind; for a
`Box`, the `if let`'s operand is the guarded handle, whose receiver is the box. Two more forms
of the same bug were found while testing and closed by the same reading: an element of a
container, `take(&mut xs[0])` (an index is a call of `index_mut`) and `take(&mut s)` under
`for &mut s in xs`. `lets_go`, which already refused a container's region when an element is
popped and moved on, refuses it through `element_root` too. A method's result `in self@home`
is not read this way: every such method of `std` returns an element, placed where it was
stored, and the program's own were already followed. `tests/run/hazards_region_homes` has the
six forms, clean under ASan and UBSan.

## The proposer asks the check's loop rule of a value it returns (T-0397; 2026-12-07)

A value made on every pass of a loop and returned through a local, `let piece = make(i)` then
`acc = piece` then `return acc` after the loop, was proposed the caller's region: the proposer
followed it to the result and never asked how often it is made. The region check refused it
(`Refusal::EveryPass`), so it went to the heap anyway, but as a demotion, the proposer and the
check disagreeing on what the corpus test holds them to agree on.

Now `kept_in`'s returned case asks it, through `result_target`: in a loop, a value goes where
the caller keeps the result only when the pass that makes it returns it (`returned_at_once`),
or when the local holding it grows from it (`storing::grown_by`, asked of the value's own
statement, which follows it to that local) and that local is declared outside every loop.
`returned_at_once` and `let_returned_at_once` moved from the check into `placement.rs` as
free functions both call, so the two read the same rule. `found` and `first_big` in
`crates/dz_flow/tests/placement.rs` keep their decisions, now the proposer's own with nothing
demoted, and `grown`, a tree growing from itself and returned, keeps the caller's region.

## Stale bytes read as `0xDD` in the checking build and under tracking (T-0371; 2026-12-07)

The checking build (T-0370) caught a read of memory Dazzle released, but not of bytes a value
still owns and a correct program never reads again: a union's old payload after it changes
variant, and a moved-from local's. Poisoning them for AddressSanitizer would draw a report
from the next whole copy of a good value, which reads every byte, so the user chose to
overwrite them instead (option 2): `0xDD`, as memory tracking fills a region it releases.

`dz_rt.h` has `DZ_SCRUB(p, n)`, a `memset` to `0xDD` when `DZ_CHECK_MEMORY` is on and nothing
otherwise, and `DZ_SCRUB_TRACKED`, always the `memset`. `dz_c` cannot see the command line's
`--track-memory`, but `std` declares its `TRACKER` only under `TRACK_MEMORY`, so a resolution
that has it writes the second (`Gen::scrub`); the reuse records are kept per build options,
so a module's C written for one is never reused for the other.

Two places write it. A union store split into one store per member (`union_stores`) is
scrubbed first: an assignment over the old value, and a temporary declared and then copied
over it whole, `s = t_2`, the form most variant changes take, whose uninitialised payload
would otherwise be copied over the old one. And a moved-from local's reset that `moved.rs`
leaves out, because nothing reads the local again, becomes a scrub of it. The elision reads
the C as text, so a scrub there would have counted as a use of the local and left more resets
in; `text_of` leaves scrub lines out, so the elision decides the same in every build. A
regular build's C has the macro calls and compiles to what it did before.

`crates/dz/tests/run.rs` reads both kinds of byte through a raw pointer: 221 twice under
`--track-memory`, a test that runs everywhere, and in the checking build under the
sanitizers, with no report, and not 221 with `-DDZ_CHECK_MEMORY=0`.

## Large blocks kept across a region's openings (T-0471; 2026-12-07)

The user asked what a game pays for 4 MiB of temporaries a frame. A list that is a `let` of
the frame loop's body is in that body's region, released on every pass; its small arrays
were bumped into chunks the pool keeps, but every array of 16 KiB or more was its own
`c_malloc`, `c_realloc`'d through each doubling and `c_free`d at the end of the frame, its
pages faulted back in on the next. Keeping the list outside the loop and clearing it avoided
that, and the user rejected relying on the idiom: a region should be like a garbage
collector, which the programmer never thinks about.

`ScopePool` now keeps large blocks too, but only those a region holds when it ends: sixteen
at most, the largest, and not one whose size is under a quarter of its capacity. A large
request takes the smallest kept block that fits; a block records its capacity in the fourth
word of its header, rounded to 16, and grows or shrinks where it is while that has room
(`resize_large`); one that outgrows it moves to the next kept block that fits and hands the
old one back if it was kept, an exchange. So a list doubling from 16 KiB lands in last frame's
4 MiB block and grows in it without a copy, and a frame's lists pass blocks among themselves.
A kept block nothing takes through eight misses, requests the heap had to serve, is freed.

The first version also gave back to the pool a kept block freed while its region was open.
`astar` showed why not: its maps take their new arrays before freeing the old, and its
searches differ in size, so freed blocks went to requests of the wrong size, the right size
missed, and peak memory rose from 11.4 to 13.8 MiB, 21%. A block freed while its region is
open now goes to the heap, as before, which can join it to its neighbours; `astar` is back to
11.5 MiB. The checking build keeps nothing, and memory tracking still moves a block it
resizes, so a stale read sees `0xDD`.

`tests/bench_programs/frame_temps` and `tools/bench_frame_temps.py` measure it: 500 frames,
each filling a fresh list to 100,000–130,000 particles of 32 bytes and formatting 2,000
labels, against the same lists kept outside the loop and cleared. Windows 11, an Intel Core
i5-13500 (20 threads), clang 21.1 and gcc 14.2 (MSYS2), `--release`, the median of ten:

| Per frame | heap | regions before | regions now | kept and cleared (regions) |
|---|---:|---:|---:|---:|
| clang | 2.232 ms | 2.115 ms | 0.530 ms | 0.524 ms |
| gcc | 2.336 ms | 2.372 ms | 0.591 ms | 0.553 ms |

Peak memory is 10.3–10.8 MiB in every build. The fresh lists now cost what the idiom does,
four times less than before. Against T-0117's gate, the regions builds' peak before and after,
the same machine, five runs each (times were noisy, the machine shared; peak memory is not):

| Program | Peak, heap | Regions before | Regions now |
|---|---:|---:|---:|
| astar | 11.6 MiB | 11.4 MiB | 11.5 MiB |
| words | 33.9 MiB | 34.0 MiB | 33.5 MiB |
| expr | 110.8 MiB | 110.5 MiB | 110.5 MiB |
| roguelike_frames | 7.4 MiB | 7.5 MiB | 7.4 MiB |
| json | 170.5 MiB | 174.1 MiB | 174.1 MiB |
| frame | 7.8 MiB | 8.1 MiB | 8.1 MiB |

`tests/run/region_large_reuse` pins the bookkeeping: forty frames of three lists grown side by
side to sizes that change from frame to frame, a helper whose region keeps a block mid-frame,
and more large blocks at the end than the pool keeps, every value summed back, with regions
off and under `--track-memory` too.

### On Linux, and a block kept only when it recurs

The same day, on Linux (a Ryzen 7 H 255, 16 threads, Debian 13, glibc 2.41, clang 19.1 and
gcc 14.2, `--release`), against master's `dz` built beside it. `frame_temps`, the median of
ten runs of 500 frames:

| Per frame | heap | regions before | regions now | kept and cleared (regions) |
|---|---:|---:|---:|---:|
| clang | 0.465 ms | 0.465 ms | 0.444 ms | 0.443 ms |
| gcc | 0.499 ms | 0.497 ms | 0.479 ms | 0.476 ms |

Fresh lists cost what kept ones do here too, but that was 4%, not four times: glibc gives a
freed large block back from its own heap, raising its `mmap` threshold once one is freed, so
the `VirtualAlloc` and page faults that were most of Windows' cost were never paid.

Three probes looked for what keeping blocks could cost. The first found a real loss: the
first version kept every large block a region held when it ended, and only a region's miss
aged a kept block. A program that fills a 128 MiB temporary in a function's region, once,
then builds 128 MiB it keeps on the heap, never asks a region for a large block again, so the
temporary's block stayed for the rest of the run: 249 MiB at the peak, where the heap and
master took 125. A region now keeps only a block that recurs: one the pool gave, or one
within twice or half the size of a block an earlier region gave back to the heap when it
ended, the last sixteen of which the pool remembers. A frame's list pays the heap on its
first two frames and on none after; the temporary goes back to the heap, and the program
peaks at 125 MiB again. It is `tests/bench_programs/load_once` now, a row of
`tools/bench_regions.py`, whose peak is held to the heap's.

The second asked whether a small list made before a big one takes the big one's block. Its
frame makes a 24 KiB list of `u64`, then a 4 MiB one. With clang, heap, master and the branch
are level. With gcc the branch takes 3% more cycles than master (2.14 billion against 2.08)
in 4% fewer instructions, which is what the heap build takes too; page faults, TLB misses, L1
and cache misses, and stores are level, and aligning functions and loops to 64 changes
nothing, so the cause is not known. Giving a block only for a request within an eighth of
its size, so the small list would not take the big list's block, cost 1% more, for the copy
into the kept block at 512 KiB, and gained nothing: the small list takes back its own block,
which recurs. It is not kept.

The third asked about the small blocks of many calls: five million calls, each formatting a
string and filling a list of eight, take 0.224 s with regions on master and on the branch,
against 0.419 on the heap, with clang. A region's small blocks are bumped into chunks the pool
keeps, and a region that ends gives its chunks back, which T-0117 built.

T-0117's gate with clang, five runs each, regions' peak before and after: `astar` 7.7 and 7.6
MiB, `words` 31.0 and 30.9, `expr` 86.7 and 86.4, `roguelike_frames` 2.7 and 2.8 (the heap's
2.6), `load_once` 124.9 (the heap's 124.9); every time within 2% of before.

The user asked what a game whose systems spike and idle gets from it, pathfinding in a
factory game, and `tests/bench_programs/frame_systems` is that frame: particles every frame,
A* queries on half of them, a 6–14 MiB spike then one to four idle frames, and labels, each
system a function with its own region, every frame timed (`tools/bench_frame_systems.py`).
On Linux T-0471 halves the large `malloc`s (12,821 to 6,943 in 600 frames) and changes no
frame time by more than 2%, either way: a `HashMap` grows by taking its new array and then
freeing the old, and a block freed while its region is open goes to the heap, so every
array the maps grow through is still a `malloc` and a `free`; only the first 16 KiB of each
list is saved. Keeping those too takes the page faults from 355k to 111k and 4% off the
median frame, for 46% more peak memory here and 29% on `astar`, which T-0117's gate refuses.
Whether Windows, where those blocks cost a `VirtualAlloc` each, makes that worth it is
T-0476, to be measured on the user's machine.

## Regions on one stack per thread (T-0476; 2026-12-08)

Measured on Windows, T-0471 left `frame_systems` 1.1 million page faults in 600 frames: the
Windows heap gives a block above about a MiB straight back to the system, so a frame that
builds a large temporary faults it in again every frame. The user reopened where region
memory comes from (D-0156): Windows first, a frame's cost predictable in counts not clocks,
speed by default. A replay of every program's allocations put a stack per thread ahead of
every allocator and pooling policy tried, near the replay's ideal, and that is what was
built.

Each thread reserves 64 GiB of address space and commits it a MiB at a time; every region
on the thread bumps into its top, and the top comes back down as regions end, in reverse
order, as scopes do. A region carries its site, a hash of where it is declared
(`open_region` in `dz_c`), so the stack knows which regions recur: a site's first ending
gives back what is above the top, and a recurring site keeps the most it reached until it
ends 16 times under seven eighths of it. An array of 64 KiB or more that must move to grow
moves to a slot of its own (1 GiB of address space, 64 a thread) and never moves again; a
block of 16 KiB or more takes a hole one freed in its region, by size class. Linux needed
three more: small pages for a reservation's first 4 MiB (huge pages everywhere made
`nbody` 6.1 MiB against the heap's 2.3), a one-off region's big holes giving their pages
back (`words` 37.6 → 31.3 MiB), and 64 KiB kept above the top after a trim, not a MiB (a
server's held memory 12.3 → 6.1 MiB). Then the costs found by looking for them: a thread
paid 35 µs to reserve and release its stack (20,000 short threads 2.37 times the heap's
time, now 1.07: the runtime keeps four released reservations for the next threads), and a
thread whose reservation fails, under Valgrind or past 2,000 threads alive or with a capped
address space, panicked; it now takes chunks from the heap, as 0.4's regions did.

Against 0.4 on Linux: `frame_systems` 0.91 of the heap's time (0.4 0.98), `json` 0.71
(0.77), `expr` 0.78 (0.84), `parse_then_build` 0.71 and 212 MiB (0.76 and 324), and the
server holding 6.1 MiB after a burst where 0.4 holds 30.8 and Rust 13.0; slower nowhere but
`nbody`, by 1%. On Windows, before the last changes: `frame_systems`' faults 1.6 million to
12.7 thousand, its frame p50 / p99 12.1 / 71.7 ms to 9.8 / 61.5; `json` 7% slower than 0.4,
which T-0480 is to settle. It costs peak where a region recurs (`frame_systems` 21.2 against
17.6 MiB), since what it keeps is what saves the faults. Set aside: allocation prediction
per site (3–4% of `json` at best), populating commits at once (no faster, 30–40 MiB more),
a memory-over-speed mode (45% slower for a server's peak only). What landing it still
takes is T-0477 to T-0481.

## The region stack sized for many threads (T-0478; 2026-12-08)

A thread's region stack is 16 GiB of address space, from 64, and its slots 8 of 1 GiB, from
64. Reserving costs the same at every size (2.3 µs from 1 to 64 GiB on Linux; giving one
back costs what was touched), so the size is set by how many threads fit in 128 TiB: 2,046
at 64 GiB, 8,191 at 16, which is 107 times the largest stack a benchmark reached (`json`,
152 MiB). With 8,000 threads alive at once, 5,955 fell back to heap chunks at 64 GiB and
none at 16. A stack that fills now falls back to heap chunks too, where it panicked: a
region may then hold both kinds, and `release` tells them apart by address
(`ScopePool::holds`). `expr` on a 64 MiB stack ran to the same checksum, 4% slower.
Windows' costs by size are T-0480's.

## The runtime's memory in one document (T-0483; 2026-12-08)

`docs/memory.md` is the region stack as it is, for whoever changes it: the parts, what it
keeps, slots, holes, threads, the heap fallback, per system, costs, and each rule's test.

## Region-stack pages given back on macOS (T-0482; 2026-12-08)

macOS takes `MADV_DONTNEED` as a hint that only deactivates pages, so a trim, a thread's end
and a one-off region's discarded holes left the footprint at its peak. There the runtime now
gives pages back with `MADV_FREE_REUSABLE`, which takes them out of `phys_footprint` at once,
and calls `MADV_FREE_REUSE` before they are used again, as Apple's libmalloc and Chromium's
PartitionAlloc do: in `pages_commit`, and through a new native, `pages_reuse` (nothing off
macOS), where a region takes a discarded hole again (`take_spare`, told by a word in the
spare block) and over what the stack keeps above its top when a one-off region that
discarded ends. Without the call the cost is accounting only (the page is resident but not
counted until the pageout scan finds it used), so the heap-chunk fallback's holes are left
so. The kernel rounds these ranges out to 16 KiB pages on Apple silicon, so a discard now
rounds in to whole system pages itself, on every POSIX system; on 4 KiB pages that is what
was passed already. `region_stack`'s C library reads `phys_footprint` from `TASK_VM_INFO`
and says pages given back are seen on macOS. Written without a Mac, from XNU's sources; CI's
macOS row is its first run. The sources and the reasoning are in the task.

## The memory programs beside C++ and Rust (T-0485; 2026-12-08)

`frame_systems`, `frame_temps`, `load_once`, `parse_then_build` and `short_threads` have a
C++ and a Rust half now, so the whole-program comparison and the website's versions tables
take them. Written as each language is usually written, with nothing pre-sized that the
Dazzle half grows from empty. `frame_temps` is where it shows most: its C++ half pays
glibc giving back every frame's 4 MiB arrays, about five times Dazzle's and Rust's time.

## The sort compares in place and partitions without branches (T-0486; 2026-12-08)

The memory programs beside C++ and Rust (T-0485) showed `frame_systems` at 1.24 of C++'s time
with clang and 2.6 of Rust's, most of it the sort. `List`'s sort is now generic over its
order (`SortOrder<T>`, `ByOrd`, `ByFunction`), so `sort()` compares in place where clang
called a function pointer per comparison, and splits small relocatable elements with a
branchless cyclic Lomuto partition, a run of equal keys in one pass, as Rust's and
pdqsort's do. The sort alone: 1,640 ms to 485 (clang), 1,020 to 475 (GCC), against
`std::sort`'s 975 and Rust's 241; `frame_systems` 8.3 s to 3.6 (clang), 6.5 to 4.7 (GCC).
It needed a checker fix: a method's own parameter bounded by a trait naming the struct's
parameter was checked with that parameter unsubstituted, so no impl ever matched.
What is left of the sort's gap to Rust is its short runs (T-0487).

## A trait's method may not share a field's name (T-0488; 2026-12-08)

`DZ0585` (§7.3) refused a field and a method of one name when the method was the struct's
own, but not when a trait's `impl` wrote it, and T-0486's first `ByFunction`, a field
`before` beside `SortOrder::before`, compiled and recursed until the stack overflowed:
`(self.before)(a, b)` called the method. `check_impl` now refuses it at the method, against
the struct's fields and its bases'. A trait's default method the `impl` does not write is
left alone: it is the trait's, and refusing it would let a trait's defaults decide what a
struct may call its fields.

## Two recurring sites in one slot of the site table (T-0490; 2026-12-08)

The run recorded after T-0486 had `frame_systems` 21% slower than the same code built by
hand, with the same instructions and 89 times the page faults. The region stack remembered
the sites a thread had ended in a table of 512 words, one slot a site, and a site's key
hashed the file's absolute path: where the benchmark tool builds it, two of the program's
sites that recur every frame shared a slot, pushed each other out, and so gave their memory
back every frame. A site now takes the first free slot of eight from its own, and its key is
the module and the file's path inside it, so it no longer depends on the folder or the
system. `frame_systems`: 4.39 s to 3.62, 612,155 page faults to 6,899. `region_stack` holds
it with two sites placed to share a slot.

## The roguelike over a long run (T-0491; 2026-12-08)

Every measurement of the region stack had been of programs of a few hundred lines. The
roguelike, played by its autopilot, now times each frame in a histogram and
`tools/bench_long_run.py` runs it at 2,000, 20,000 and 200,000 turns against the heap and
0.4: over 100 games and 833,580 frames the three builds are within 3% in run time and within
3 µs at the median, 99th and 99.9th percentile, and their peak grows from 2.4 to 7.6 MiB
alike, the game's own history and log. The region stack scales with it as the heap does,
and keeps nothing it should give back. It cannot show more: a turn-based frame of 13 µs
gives a region little to do. A real-time game under load is T-0492.

## A real-time game over a long run (T-0492; 2026-12-08)

`tests/bench_programs/game_frames` is the game T-0491 could not be: two armies of up to
20,000 units steering by flow fields, colliding through a grid rebuilt every frame, bursting
into up to 60,000 sparks, drawn through a list of keys sorted every frame, with a minimap, a
HUD, a kill feed, autosaves, waves and new levels, half a millisecond a frame, every system
a function with its region and the world `main`'s. `tools/bench_long_run.py` takes the
program (`--program`, `--lengths`) and runs it at 1,000, 10,000 and 100,000 frames. Run time
and frame times were the heap's or better at every length, 0.4's a third slower, but the
region stack's peak grew with the run, to 77.9 MiB at 100,000 frames against the heap's
4.9: T-0494. After it the peak is 8.8 MiB from 10,000 frames to 100,000, the run 0.99 of the
heap's, the 99th percentile the heap's, and the page faults 9,238 to its 123,911. On the way:
T-0493, an `if` the checker refuses, and T-0495, a leak 0.4 has too.

## A region that grows under another grows on the heap (T-0494; 2026-12-08)

The world's lists are in `main`'s region, at the bottom of the stack; a system that grew one
while its own region was open, with the world's chunk full, pushed a segment on top of the
system's, which then could not come down when the system ended, so every frame opened above
it. A region whose chunk is not the top segment now grows by a heap chunk, as a region on a
full stack does. One whose first allocation comes while another is open still takes a
segment, since telling the two apart would cost every region's opening; it strands at most
once. `game_frames`' peak at 100,000 frames went from 77.9 MiB to 8.8, flat from 10,000;
every other program's time, peak and faults are unchanged, `expr`'s slightly lower.
`region_stack` has a rule for it, which left 65 MiB committed before and 1 after.

## An `if` arm that reads an element, and literal arms that must fit (T-0493; 2026-12-09)

`let s = if k { xs[0] } else { 4 }` on a `List` was refused as having no value: the arm was
a `&u8` from `index`, which `let x = xs[i]` reads as the element (D-0140) but an arm did
not, and arms that do not join became `void` unseen. The user extended D-0140 to arms
(r232): an arm or block whose value is an element read takes the element's value, through
`read_element`, shared with `let`. Arms that disagree where a value is wanted are now an
error at the arm that differs. Found on the way: a literal arm never took its `if`'s type,
so `if k { x } else { 300 }` with `x: u8` gave 44; it is now typed and range-checked.

## A long-lived region reuses the small blocks it frees (T-0495; 2026-12-09)

A region that lives as long as the program, `main`'s holding a game's world, kept every
small block freed in it to its end: a world of boxes, one dying and one born each frame,
reached 253 MiB in 4 million frames where the heap held 1.8. Only a `realloc` or an
allocation of 16 KiB or more took a hole, and even those missed odd sizes: a 72-byte block
freed is in the class of 64, and a 72-byte request looked only in the class of 128. Three
prototypes were measured on Linux and Windows; the one built is B without its change to
`alloc`: a small block takes a hole on `alloc_slow`'s path, once its chunk is full, and a
request also takes the head of its own size class when that block is big enough. `alloc`
stays a size test and a bump. The world of boxes now holds 1.9 MiB, at the regions' speed,
and nothing else moved but `json`, 2 MiB less. A from-the-heap option (A) fixed the memory
too but ran at the Windows heap's speed, 40% slower there.

## Short runs sorted by networks (T-0487; 2026-12-09)

After T-0486 the sort's short runs were insertion sorted, mispredicting about once an
element. Small elements that move as bytes now take a sorting network for their run's
length, from one table of networks for every length 2 to 16, Batcher's pruned, so a pair
swaps or not with no branch. The spelling of that swap mattered: clang branches on an `if`
or an offset times the comparison and GCC on a select of values or pointers, but neither on
a two-element array of positions indexed by the comparison. Reading the array into a local
was worth as much again, since without strict aliasing every store made the compiler reload
it. 300 sorts of 85,000 `u32`s and `u64`s: 990 ms to 695 with clang, 957 to 654 with GCC,
Rust's 472; branch misses now Rust's. `frame_systems` 3.62 s to 3.11, under Rust's 3.20.


## A long string's first block is what it needs (T-0489, first part; 2026-12-09)

A string leaving its 15 inline bytes took 32 bytes, then doubled. Most long strings are made
once at their length and never grow, so a 22-byte name kept 10 bytes it never used. The
first block is now the length and its zero rounded up to a word, then doubling as before,
as Rust's first block is the length. `parse_then_build` 210 MiB to 187 and 0.229 s to
0.218; `words`, `json` and `expr` did not move. Rounding to 16 gave strings of 22 to 31
bytes the same 32, and measured nothing.

## A 24-byte `String` on a 64-bit target (T-0489, second part; 2026-12-09)

`String` was four words: two of inline text or a pointer and its room, the length, the
allocator. On a 64-bit target it is now three, as Rust's is: a short text's length rides in
the third word's top byte above the allocator's address, and a long text's length fills that
word with its top bit set, its allocator moving into the word in front of its text, as a
`Box`'s does (D-0104). Every long text has that word, the heap's too, so no code in
`String` names `Allocators::Global`: an earlier try that kept a zero for the heap had
`#[no_heap]` refuse every function that grew a lent string. `parse_then_build` 0.214 s to
0.204 and 187 MiB to 172; `json` 4% faster, 168 MiB to 151; `words` 5% faster.

Three things the compiler and `std` key on `String`'s shape held the layout in place: the
third word stays typed `^mut Allocator` and is read as a word, since placement finds a
placed type by an allocator field (`holds_allocator`); the drop reads its fields in place,
since a region skips a drop that calls nothing but `free` (`Frees`); and the short length
is not in the text's last byte, as libc++ keeps it, which cost `words` 30% when every
`push` read it back. Two checks needed teaching: `#[no_heap]` follows an allocator's root
through arithmetic as it did through casts, so one read at `m_store[0] - 8` roots at the
string; and the tracker's `scan`, which `elements_guard` uses, finds a block through a
pointer one word past its start, which it had missed for every `Box` too.

A 32-bit target, the web, has no byte above its addresses, and keeps the four-word `String`,
16 bytes there (the user's call): `string_32.dz` under `#if POINTER_32` beside
`string.dz` under `#if POINTER_64`. Nothing runs it until a web build does (T-0501), so
`std_ownership` checks `std` for the web too.

`String` is the first part of `std` that no build can do without to sit behind an `#if`, which
found two places that skipped the step choosing a branch. The driver skipped it once parsing
had failed, so in the editor a half-typed line would have taken `String` away from hover and
completion; the editor now chooses, saying nothing, as it already expanded macros after a
parse error, which also lets a broken program reuse the clean one's checked `std`
(`prelude_cache`). And the resolver's, checker's and ownership tests resolved without it, so they
had never seen `TypeMap` (under `TYPE_INFO`, on by default): they now choose as a default
build does, through `dz_driver::cfg`, and `hir_typed`'s snapshot prints `TypeMap`. The containers keep their allocator field
(the user's call, "Not now, String only"); T-0489 has the measurements.

## Regions on 32 bits, and on the web (T-0479; 2026-12-09)

The region stack's sizes did not fit a 32-bit `usize`: 16 GiB a thread and 8 slots of 1 GiB.
They are now chosen by `#if POINTER_64` / `POINTER_32` (T-0499's flags): on 32 bits a stack
of 256 MiB and 4 slots of 64 MiB, 512 MiB a thread at most, where the most any benchmark
reached is `json`'s 152 MiB and three slots. A literal search of `std` found nothing else
past 32 bits that is a `usize`: the hashes' constants are `u64`.

D-0156 had put the web among the 32-bit targets with virtual memory. It has none:
WebAssembly's memory is one range that only grows, and Emscripten's `mmap` is `malloc` and a
zeroing, so a "reservation" of 256 MiB would take and zero 256 MiB per thread. The user
chose heap chunks there from the start, D-0156's path for a target without virtual memory:
`SCOPE_RESERVES`, false under `#if OS_WEB`, makes `has_stack` and `take_slot` answer no
before they reserve. No 32-bit build runs yet (this machine has no 32-bit C library, and
`dz` has no 32-bit Linux target); `std_ownership` checks `std` for the web, and T-0502's
corpus under Node is the first run.

## A thread's first commit is the margin, not 1 MiB (T-0517; 2026-12-09)

On Windows, `short_threads` ran 1.07 to 1.18 times 0.4's time and slower than its own build
with regions off. Each of its 20,000 threads opened one small region, committed a whole
`SCOPE_COMMIT` of 1 MiB for it, and, the region's site being new to the thread, trimmed the
stack back to the 64 KiB margin as it ended: a `VirtualAlloc` and a `VirtualFree` a thread,
about 6 µs. An experiment with `SCOPE_COMMIT` at 64 KiB closed the whole gap; the change
kept is the stack committing by doubling from the margin up to 1 MiB, then by 1 MiB as
before, so a big region pays four more commits rather than sixteen times as many. A thread
whose regions stay small now commits the margin and gives nothing back: `short_threads` 1.009
s against `master`'s 1.100 and 0.4's 1.036, level with regions off; every other memory
program unchanged.

## Slots stagger where their arrays start (T-0526; 2026-12-09)

`ecs_frames` (T-0524) with its world in `main`'s region ran 3x the cycles of the heap's for the
same instructions: every slot starts on a 1 GiB boundary and its array 64 bytes in, so a
query's storages, walked at the same row, all sat at one offset modulo 4 KiB, in the same
cache sets, their loads waiting on stores to other arrays (4K aliasing). Each slot's array
now starts 576 bytes further in than the slot before's (`ScopePool::slot_start`), and a
pointer finds its slot by rounding down (`slot_of`): 0.645 s to 0.246, the heap's 0.224. The
other programs that use slots are level.

## A drop that prints is not skipped in a region; a method named `drop` is warned of (T-0435; 2026-12-10)

T-0435 reported a drop that prints skipped for a value built in a region. It was not a drop:
`fn drop(&mut self)` inside the struct's body is an ordinary method since drops became
`impl Drop for T`, run by nothing, in a region or on the heap. The real drop runs in a region,
as `tests/run/drop_prints_in_region` now holds. The parser warns of the look-alike, DZ0221.


## No program names an allocator (T-0159, r251; 2026-12-10)

The user's call of 2026-12-06: the allocators were the one way around the ties, so they are
`std`'s alone. `Allocators::Temp` and `TempArena` are deleted; the `Allocator` trait,
`Allocators` and its `Global`, `Heap`, `ScopeArena` and `OwnerArena` are `pub(module)`, which
hides them from programs and leaves them to `std`'s files and the compiler's lookups by name.
A program naming one gets `DZ0301` with a help pointing at C's `malloc` through a recipe;
`#placement` outside `std` is the new `DZ0917`. The run programs that took raw memory from
`Global` import `stdlib.h` instead; `tests/run/allocators` went, and with it the tracked
build's test of frees into the wrong allocator, which only `std` can now make. The
arena's API, one call at a time, lost its tests with `region_arena`'s hand-driven half:
T-0532 is to give `std` tests of its own. `elements_guard` survives over a `List<String>`
with regions off, since its guard follows only tracked blocks, and a program's C memory is
not tracked.

Rewriting `iterator` moved the editor-mode corpus's damage points, and one found a cascade:
an `impl<> Drop for Buffer<T>` whose `T` no longer resolved cost `Buffer` its `drop`, so
it was also told it owns a resource it never releases (`DZ0412`). `special_owner` now reads
an argument that did not resolve as the parameter it was meant to be.

## Counting characters eight bytes at a time (T-0533; 2026-12-10)

`parse_then_build` ran at 1.10x C++'s time with g++. A third of its instructions were
`Text::len`, which counts characters by reading every byte with a branch each: gcc kept the
loop byte by byte, about ten instructions a byte, where clang vectorised it. `count_chars`
loads eight bytes into a `u64`, as `HashMap` loads its control groups, finds the
continuation bytes by their top two bits and sums them with a multiply; `Text::len` and the
formatter's count for padding use it. The Dazzle half went from 232 to 187 ms with g++ and
208 to 192 with clang, 0.88x C++ with both, and from 3.95 to 3.06 billion instructions
(C++ 3.37). The C++ and Rust halves take byte lengths, where the Dazzle one counts
characters, so it still reads text the others do not.

## A long-lived region keeps a list rebuilt every frame bounded (T-0522; 2026-12-10)

An ECS with its world in `main`'s region, its systems replacing a 2 MB list each frame,
committed 604 MiB in 200 frames on Windows, where the heap committed 35; the discard of big
holes (docs/memory.md section 5) hid it from the working set and cost 80 ms of the frame
time. Probing `ScopeArena`'s big-block paths found three causes, none of them the discard:

- **8 slots were too few.** The world holds about thirty arrays past 64 KiB for its whole
  run, so the lists built after them found no slot and doubled by bumping. 64 slots of 256
  MiB now (`SCOPE_SLOTS`, `SCOPE_SLOT`), 16 GiB a thread once it needs one, where 8 of 1
  GiB were 8; 64 is what `m_slot_held`, a `u64`, holds.
- **`take_spare` looked at one block.** The head of the class below a size, never above: a
  480 KB list bumped fresh beside a 1.9 MB hole each frame. It walks 8 of the class below
  now, and for 16 KiB or more up to 2 classes above.
- **Lists grew in place in a long-lived chunk.** With a system's region open above the
  world's, the world's region took heap chunks, each twice the last (T-0494); a list grew in
  place into the newest one's free room and was freed in its middle, where the next frame's,
  bumped at the new top, never went. A big array growing past `SCOPE_BIG` in a region whose
  site has not ended before now moves to a slot even where it could grow in place. A
  recurring region still grows it in place.

A slot committed by doubling, so with the third change a 64 MiB list in a one-off region
committed 128 (`region_stack`'s one-off site); it commits what it needs or a quarter more
now. Stopping the discard once a region took a discarded hole back was tried and dropped: a
one-off map's smaller array takes its last table's bigger hole, and the map held every
table it doubled through.

The ECS in `main`'s region: 22,000 page faults against 136,000, 93 MiB committed, the whole
run 0.500 s against the heap's 0.668. Every program of `tools/bench_memory.py` the same as
before within noise. `region_stack`'s rule 10 holds it: a 1.7 MiB snapshot rebuilt from a
function with its own region open, 200 frames, grew 48 MiB before and 1 MiB now.

## What another thread may grow is in a shared region (T-0521, D-0161, r252; 2026-12-10)

A world lent to its systems' `parallel` block went to the heap with every list made for it,
since a region is grown only by its own thread; a 2 MB list rebuilt each frame then took fresh
pages each frame on Windows. Prototyped behind a switch, measured, and made the rule by the
user's call: what is lent, and would be in a block's region, is in that block's **shared
region** instead.

- **`std/memory/shared_arena.dz`**, `SharedArena`: one spin lock on an atomic word around
  every operation; small blocks bumped from heap chunks of 64 KiB to 1 MiB and kept by size
  class when freed; big blocks a `malloc` each, rounded to a power of two and kept with their
  pages when freed, grown in place while they fit; everything freed when the scope ends. Under
  memory checking every block is its own `malloc`.
- **Placement** (`dz_flow/src/placement.rs`): while a site is proposed, a lent local no
  longer ends the walk as "lent to another thread"; it is noted and followed, and a site that
  lands in a block's region becomes `Decision::Shared` for that block. Anywhere else it keeps
  the heap with the old reason. A value lent `&mut` to a `parallel` call is followed the
  same way in `fate_as`, where it used to leave as "given to a call in `parallel`".
- **Codegen** (`dz_c/src/lower.rs`): `open_shared` declares a block's `SharedArena`, its
  drop first among the block's so it runs last, and `call_placement` passes it.

The langbench ECS: 0.578 s to 0.450 s serially, 0.473 to 0.419 with its systems in
`parallel` (Goose 0.367), page faults 184,714 to 15,056, peak commit 35.0 to 50.1 MiB;
`ecs_frames` 0.276 s to 0.222. Found on the way and filed: a shift of mixed integer widths
checks clean and then fails in the backend (T-0535).


## A shared region holds what the heap would, not twice it (T-0539, 2026-12-10)

The shared region rounded every big block up to a power of two and kept every block a growing
array left behind, so a lent world held 3 to 5 MiB more than the same world not lent, for no
speed. A big block is now the size asked; a block growing takes a kept one at most four
times its size, else grows by `realloc`, and gives the block it leaves back to the heap; a
block asked for new takes a kept one at most twice its size. The bounds were measured (the
task has the table): with no bound on growing the arena kept ten 2 MiB blocks at the end of the
serial ECS, and with twice the snapshot faulted its 1 MB step in every frame.

`ecs_frames`, lent and fresh, 17.7 to 14.2 MiB, as fast; the langbench ECS 45.5 to 40.2 MiB
serially and 44.1 to 34.4 in `parallel`. The parallel run is 4 to 5% slower: its page faults
are mostly the heap's, from the results its `parallel` blocks make each frame, and blocks the
arena gives back now share the heap with them.

## T-0547: small reallocs back to looking at two heads (2026-12-10)

An A/B of the bench suite before and after the day's Windows commits (37c9282f against
14ce5963, Linux, clang) found `json` doing 2.3% more instructions, all in `ScopeArena`.
T-0522's walk of up to eight blocks in `take_spare` ran for every size, and `json`'s small
strings asked 686,540 times, mostly missing; the bigger `take_spare`, and `keep_spare` beside
T-0522's new code in `realloc`, also stopped being inlined. A block under `SCOPE_LARGE` now
looks at the two heads alone, as before; a bigger one goes to `take_big_spare`, T-0522's
lookup unchanged. `take_spare` and `keep_spare` are `#[inline]`, so that no longer rests on
LLVM's budget. `json` 1,745 M to 1,712 M instructions (1,706 M before T-0522; the rest is
the size test T-0522 added to `realloc`). Every other program the same instructions or fewer,
memory the same within 0.2 MiB.

## T-0548: `dz placements --heap` (2026-12-10)

The user's ask: a way to see only what leaves a region. `dz placements --heap` lists the
sites on the heap or in a shared region, each with its reason and, where the use that decided
a heap placement is on another line, that line; then how many of all the allocations those
are. A result or a home is left out, since its caller's site is listed. A reason naming a call
through a function value said "passed to `a function value`", quoting words as code; it says
"passed to a function value" now (`call_quoted`), in the hover too.

## T-0549: a command-buffer form of ecs_frames (2026-12-10)

The user's answer to T-0541 without a language change: systems that never kill the world
they are lent, which ask a command buffer instead, flushed after each system where the world
is made. `ecs_frames` has it as a third world form, `buffered`; every form prints the same
checksum, now held by the suite through `forms_args.txt`. `dz placements --heap` found two
things in the way: lists assigned to the buffer's fields went to the heap (handed over by a
`sends` method now), and a stale rule in `lend_keeps` (T-0550). With both, the world, buffer
and lists are in `run_buffered`'s region. On Linux that costs what `alone` does, 6% more a
frame and 28 MiB more than the shared region: transparent huge pages in the slots (T-0551).
Windows is not measured yet.

## T-0550: a container lent through a function value keeps its region (2026-12-10)

`lend_keeps` gave up on a call through a function value, "a function value has none [clauses]
yet", written a day before r120 gave function types `sends` and `in`, held to what they hold
(DZ0584) and followed at the call by `signature_at`. So `ecs_frames`' command buffer, its
contents handed to the world by `apply` and the world then lent to a system from a list, went
to the heap. It reads the type's clauses now; a C function pointer's, unknown, still lose it.
The test is on `ecs_frames` itself: a small program of the same shape did not reproduce it.

## T-0551: a slot's first 4 MiB in small pages (2026-12-10)

On Linux with transparent huge pages `always`, every slot past the first had huge pages from
its first byte, since T-0476's rule covered a reservation's start and the slots are one
reservation: an array of 100 KB took 2 MiB, and `ecs_frames`' world in an ordinary region
held 39 MiB against 11 in the shared one, 5% slower a frame. `grow_slot` now makes a slot's
first 4 MiB small pages before its first commit (`pages_small`, `MADV_NOHUGEPAGE`; nothing on
Windows or macOS). The world in a region: 10.4 MiB, as fast as the shared region. `json` pays
about 3,000 faults more, 5 ms once a run; 2 MiB was tried, and held more for arrays of 2 to 4
MiB.

## T-0552: what the corpus sends out of a region, pinned (2026-12-10)

A snapshot in `dz_flow/tests/placement.rs` of every heap and shared-region site in
`examples/`, `tests/run` and `tests/bench_programs`, with its reason, as `dz placements --heap`
prints it: 296 sites in 172 programs, C++-importing ones left out (their headers depend on the
host). T-0550 sat a month because nothing failed when a placement moved to the heap; with its
fix reverted, this test fails.

## T-0553: a before-and-after gate, tools/bench_ab.py (2026-12-10)

The last commit against the working tree, or any two compilers, over the bench suite: time,
peak MiB, page faults, and callgrind instructions with `--instructions`, with what moved
marked. Against the compiler before T-0551 it marks `json` worse in time and faults, as it
should. CLAUDE.md now has every change to where memory goes run it before it is committed.

## T-0554: the allocator's thresholds, and what holds each (2026-12-10)

Each of 24 thresholds was changed in turn (54 changes) against the eighteen memory programs of
`tests/run`, then through `tools/bench_ab.py`: 49 failed no test, only `region_stack` noticed
any, five are held only by benchmarks, seven matter only on Windows or paths the suite never
takes (now in T-0480). `region_stack`'s probes line had been vacuous since T-0495 moved its two
sites out of one slot; `dz_c`'s `region_sites` test now fails when they part. The gate runs
`ecs_frames`' forms and ignores 2% memory noise. Section 12 of `docs/memory.md` is the table;
T-0555 (two cliffs) and T-0556 (unnamed numbers, the 4 MiB written twice) are what is left.

## T-0556: one rule for small pages, the unnamed numbers named (2026-12-11)

`SCOPE_SMALL_PAGES` in the pool now gives both the stack and each slot their first 4 MiB in
small pages; `dz_pages_map` no longer does it for every reservation. The decay's seven eighths,
`grow_slot`'s quarter and `slot_start`'s 4096 are named. The gate marked nothing.

## T-0541 closed, no change to `lends` (2026-12-11, D-0163)

The user's call, once the shared region measured no dearer than an ordinary one on Linux
(`ecs_frames` lent 1.110 ms and 11.1 MiB a frame, buffered 1.122 ms and 12.0 MiB). A world
kept in a region uses a command buffer (T-0549). Reopened if Windows differs; then a property
of the world's type first.

## The region check follows an arm's value out, as the proposer does (T-0563; 2026-12-11)

The roguelike's gear names, each made on every pass of `read_armoury`'s loop as an arm's
value, kept by a `let` and pushed into a list that keeps everything, were placed by the
proposer where the caller keeps the armoury and refused by the region check, whose loop
rules climbed only through what holds a value and stopped at the arm. Safe, since a refusal
is the heap, but `master` failed the test that the two agree. Both now climb out of a block
to the `switch`, `if` or `or` it is the value of (`placement::value_parents`, `held_top`).
`bench_ab`: the same instructions on every program.

## T-0480: the Windows thresholds, and 0.4 again (2026-12-11)

The seven thresholds T-0554 left to Windows, each at a quarter and four times its value in
a `dz` of its own, on the i5-13500 with clang. The commit sizes and the slot steps moved
nothing there either. `SHARED_GROW_SPARE` is held by the langbench ECS, as T-0539 found (2:
10% slower; 64: 45.6 MiB against 40.7). `SCOPE_SPARE_WALK` at 1 was marked slower twice on
programs not seen to take it, so the walk stays. The shared region costs nothing against an
ordinary one (`lent` against `alone`). Against v0.4.0, every program the evening run left
open is now faster, with less memory and fewer faults. `frame_systems` is the exception: it
holds 1.9 MiB more, its recurring peak. T-0550, landed before the gate, was measured too: 6%
faster on `ecs_frames`' buffered form, 1.3 MiB more at its peak. That form still faults
420 pages a frame in a region, which is not the discard or the decay: T-0564. Tables in
T-0480 and `docs/memory.md` section 12.

## T-0565: CI holds peak memory and page faults (2026-12-11)

`tools/bench_pins.py`, a step on every row of CI's matrix. It holds each bench program's
median peak and faults, `ecs_frames`' forms included, to `tests/bench_programs/pins/`, per
system and compiler, and fails on a move either way. Time is left to `bench_ab.py`: a runner
moves it too much, while peak and faults move by a few pages. The first pins showed that
`ecs_frames fresh buffered` faults in modes, 63, 87 or 112 thousand times for one binary and
input. That row is pinned as a range, and the modes are T-0564's first lead. Windows is pinned
with clang and `cl`. Linux and macOS get their pins from the first CI run, whose log prints
them.

## A home is read through every part of its container (T-0564; 2026-12-11)

`ecs_frames`' buffered form built its snapshot on the heap every frame while `dz placements`
said its region. A value placed in a container's home is built in the allocator the container
keeps, and a container that keeps none is reached through its parts; the C read the first,
`cmds.seen`, which `apply` had emptied with `take`, leaving a default list on the heap. Any
part's allocator lives at least as long as the container (D-0097), so `home_placement` now
takes the first of up to four parts that is neither null nor the heap. The fresh buffered
form: 87,413 faults to 3,518, 276 ms to 207, 15.7 MiB to 13.3, even with its kept form; no
other program moved. Its pin, a range of 63 to 112 thousand faults, is one value again: the
modes were the Windows heap's. Whether `take` should leave a field in its container's home
instead of the heap is left to the user.

## What a change to memory may trade (2026-12-11)

The user's rule, in `CLAUDE.md`'s conventions: no bench program may get worse past the noise,
whatever the others gain, and within one program up to 2% more peak for each 1% faster,
capped at 10% or 4 MiB. The noise was measured with one build on both sides of `bench_ab`
on Windows (clang, `--release`, 7 runs a side): time moved up to 2% (an earlier run, 3.1%),
peak 0.1 MiB, faults a few dozen. So time is judged past 3% on Windows; on Linux
`--instructions` is finer. Made after this session's trades had no rule to settle them:
T-0550 bought 6% for 1.25 MiB, `SHARED_GROW_SPARE` 9% for 3 MiB.

## `take` leaves `x` empty in its own home (T-0566; 2026-12-12)

The user's call on T-0564's finding: what `take(&mut x)` leaves goes where `x` was placed, not
on the heap. `take`'s `let fresh: T` had no expression, since for a type parameter the checker
had no constructor to call, so placement never saw it and the C built the instance's field
defaults, the heap's allocator among them. It is now `ExprKind::Defaults`, a site built in each
instance as `let x: U` is where `U` is written, its no-argument constructor run with its
defaults given (it took only the field defaults before), and placed: a function's
`sends v to x` now places `v` in the home of what `x` lends, as a method's `sends v to self`
did, and a `let` handed to a function call, returned or not, counts as surely given. `take`'s
default is "home: where `x` lives", `x->m_allocator` for a list.

The peak the task feared in `main`'s region did not come: slots and the discard reuse what each
frame drops, and the queue there beat the heap at once. It came in a region that recurs. A
level's region held its queue, taken and refilled each frame: 412 MiB by the level's 100th
frame, against the heap's 10.8, because the emptied list grew at the top, moved up past the
labels pushed between its events, while each frame's batch was dropped below it, and a
recurring region keeps its holes until it ends. So
in a region that recurs and holds a hole of 64 KiB or more, a big array growing in place now
moves to a slot, as T-0522 made it do in a region opened once. `double_buffer`, a new bench
program in all three languages, is that queue: 2.7 s to 1.3 s in a level's region at 11.8 MiB
against 10.8, and 2.6 s to 1.4 s in `main`'s at 8.7 against 10.1, a million page faults to
five thousand. No other program moved. `region_stack`'s rule 11 holds the allocator's part:
150 MiB without it.

The suite found the region check behind the proposer: it followed a value into its home
only through a method's `sends v to self`, and now reads a function's `sends v to x` too, so
`staying_across_modules`' list given to `report::file` is built where the list it is filed in
lives. `DZ0590`, a generic `let x: T` instanced with a type that has no defaults, looked for a
`let` with no value; `take`'s has one now, and `dz_mono` reads it as none.

## A value assigned to a field of a local lives where the local does (T-0398 item 1, r274; 2026-12-13)

Found by LangArena's `Binarytrees::Obj`, ported line for line from the C version:
`node.left = Box<TreeNode>(tree_new(…))` went to the heap, "only a `let` gets a region",
so each of a tree's two million nodes was a `malloc` and a `free`, as in C, and each box's
allocator word made a 24-byte node a 48-byte glibc block. Written as one struct literal the
same program ran 6.5x faster, so the cost was where the compiler put the boxes, not the work.

`held_target` already placed a value assigned to a whole local where the local lives, outside
a loop the local outlives (T-0146). `field_root` now follows a target through fields and tuple
parts held by value to its local, as the region check's `local_root` does, and the same rule
places it there: in the local's block, or with the caller when the local is returned. The
region check needed nothing: `region_assign` already accepted a region value assigned under a
local declared at or outside the region's frame. Outside a loop the local outlives a field is
assigned at most once in the local's life, so what it replaces stays only that long; on every
pass of such a loop, and through a reference, `self` or a parameter, it is the heap as before.
The refusal left says "which is not a local of this body nor a field of one".

| `Binarytrees::Obj`, unchanged | time | peak |
|---|---:|---:|
| before | 4.88 s | 97.8 MiB |
| after | 0.73 s | 67.7 MiB |
| C (clang) | 2.13 s | 66.6 MiB |
| Rust | 2.35 s | 67.7 MiB |

Four sites of `tests/run` left the heap (`h.inner`, `store.saved`, `shelf.slot` and
`shelf.slot.asset`) and none moved to it; no bench program assigns this way, and
`bench_ab --instructions` counts the same instructions for every one. `tests/run/field_assigned`
is clean under valgrind with regions on and off. `no_heap_function_value.dz` needed a heap
allocation through a function value, which its `grow` made by assigning a field: it now
assigns on every pass of a loop.


## T-0509: on Windows the region stack's pages come from placeholders (2026-12-14)

On the i7-7700 (Windows 10 19045) `json` was no longer slower than 0.4 as a whole (0.95 of
its time with `cl`), but its parse was 23 ms slower, with fewer page faults than 0.4's. On
heap chunks instead of the stack the parse took 0.4's time with the same faults; reusing
holes, the doubling and the number of commits moved nothing. A C program touching 128 MiB
found the cause alone: there, the first touch of a page committed into a range reserved
earlier, as the stack's and the slots' are, costs about 1.9 µs, and of one in a range
reserved and committed in one call, as `malloc`'s big blocks are, 0.5 to 0.8. The commit call
itself is cheap. This was the evening profile's "each fault costs about twice as much"
(T-0480).

So the Windows pages natives reserve a placeholder (`VirtualAlloc2`, Windows 10 1803), and a
commit splits the range it asks for out of the placeholder and replaces it with a piece,
reserved and committed in one call, whose pages fault at about 0.85 µs. A decommit gives the
pieces inside its range back to placeholders and joins them, so the stack grows into pieces
again: a piece's pages decommitted and committed again in place fault at the slow cost. No
call to the system crosses from one piece to the next (decommit, commit and discard each fail
across two), so each native walks its range a piece at a time, and reads each with
`QueryVirtualMemoryInformation`, which reads the allocation itself in 0.85 µs: `VirtualQuery`,
tried first, walks the page tables of what it reports, 5 µs on a 1 MiB piece and 1.3 ms on
128 MiB committed, and cost `json`'s end 7 ms. Without placeholders (Windows before 1803), or
where reserving one fails, the reservation is plain and the natives do what they did. `std`
and the natives' contract are unchanged, and so is what a region keeps: the same pages are
committed and touched, and peak and faults move by tens of faults at most.

`json`'s parse went from 142.9 to 113.2 ms (v040 112.1), the whole program from 356.9 to
326.5 ms (v040 378.0; `cl`, each phase timed, 11 runs). What it costs: a commit is three calls
where it was one, and giving a piece back costs about 0.1 µs a page more than decommitting
it; `json` spends 14.5 ms in the natives where it spent 9.1, most of it giving 167 MiB back
at its end.

Most of what makes a piece cheaper is that Windows maps pages written in order in one, past
its first 64 KiB, a whole aligned 64 KiB at a fault, where a plain reservation maps the page
that faulted. So a piece being filled holds up to 15 committed pages beyond the last one
written: `ecs_frames`' forms whose world is in a function's region grow eight slots at once
and hold 79 to 93 pages (316 to 372 KiB) more at their peak, the same build with plain
reservations none, under the pins' tolerance and `bench_ab`'s mark. A stack grown and
trimmed, slots grown and trimmed, and `ecs_frames`' own calls replayed with every committed
page written each took the same pages both ways. Over the suite with clang, `json` (0.93),
`expr` (0.89) and `astar` (0.95) were faster and nothing was worse past the noise of a machine
that was busy throughout; with the fastest of 11 runs `parse_then_build` was 0.93 of
`master`'s time. Measured on Windows 10 only: T-0658 measures it on Windows 11, where the
i5-13500 never showed `json`'s gap. The record is
`tests/bench_programs/frame_systems/windows-json-2026-12-14.md`.

## `#[no_heap]` takes a returned local as moved, as placement does (T-0668; 2026-12-15)

The roguelike's whole frame marked `#[no_heap]` (T-0138) was refused at three calls, each to a
function that builds a list in a local and returns it (`World::bands_in_sight`,
`World::quest_lines`, `path`), labelled "a copy, built on the heap" on the `return out`.
None is a copy: placement builds each list "where the caller keeps it" and the C builds it in
the caller's `*dz_out`. The check counted every value a `return` takes from a place as a copy,
where placement's `copied_by_value` says a local returned is moved, never copied; it now says
the same. What the local was built in still counts, so a returned list placement puts on the
heap (made on every pass of a loop, `tests/errors/no_heap_returned_heap_local.dz`) is refused
at its allocation. The first run over everyday code (T-0143) had missed it because none of
its functions called one that builds and returns a value. Only the check changed, not where
anything is placed, so nothing was measured.

## A plain part read as a block's value leaves its local in place (T-0669; 2026-12-15)

Found going through the roguelike's heap sites (T-0138): `let high = if x.score > y.score
{ x.score } else { y.score }` sent `x` and `y`, two whole `Game`s, to the heap in
`breakout_sim`. The walk from `x` reached `x.score` as a copy, through the field arm of
`fate_as`, and then the statement it is the value of, whose tail-value arm returned "the
value of a block" outright, where every other arm there lets a copy stay. It now stays when
the value is a copy of a plain type (`TypeTable::plain`), whose copy and move are the same
bytes. Not every copyable one: a part that owns memory read as a block's value is a move
(`{ x.bricks }` and then `x.bricks` is `DZ0401`), and the local still leaves with it.

`breakout_sim`'s two lines left the corpus snapshot and none came. `bench_ab
--instructions`: every program 1.0000x, as no bench program reads a plain part as a block's
value. The test is `a_plain_part_read_as_a_block_value_leaves_its_local_in_place`.


## What a block's value is built from goes where the value goes (T-0670; 2026-12-15)

T-0334 put a block's own value where the `switch` or `if` it is the value of lives, but what
that value was built from, an arm's local moved into it or the arguments of the call that is
it, still left as "the value of a block". The escape walk now follows the value out the same
way, `valued_by`, with two differences from a site: what an arm reaches is never stored as
surely as an argument (`direct: false`), and a value that only stays is held by the `let`
keeping the block's value, not by the arm it was made in. The region check already followed
a block's value out and refuses none of it.

The roguelike's heap sites went from 89 to 66, `tree_for`'s behaviour trees. `json`'s two
lines stayed on the heap with their reason corrected, "stored in `self.m_plans[…]`", which is
where the same code goes outside a block. T-0669's `owning_part` now keeps `x` in its region
with `kept`. `bench_ab --instructions`: every program 1.0000x, as no bench program builds a
block's value this way. The test is `what_a_block_value_is_built_from_goes_where_the_value_goes`.


## What a constructor keeps goes where the value constructed goes (T-0671; 2026-12-15)

An owning value passed by value to a constructor of the program's own went to the heap,
"passed to `Named`", even when the value constructed was in a region and the constructor
only moved it into a field. A struct literal's field already went with the struct. A
constructor has no result type to write `in a@home` on, so placement reads it from the body,
as it already reads which parameters stay in a call: a parameter used once, as the whole value
of a top-level assignment to a field of `self`, is an owned part of the value
(`Staying::ctor_kept`). The proposer and the region check both read that one summary, and
treat such an argument as `in a@home`.

The roguelike's heap sites went from 66 to 64, its formulas' trees and text. `std`'s
`BinaryHeap(list)` keeps its list, so `tests/run/binary_heap`'s line left the corpus
snapshot. The test is `what_a_constructor_keeps_goes_where_the_value_constructed_goes`.

## What is taken out of a value a call returned (T-0784; 2026-12-22)

`names.push(tmp.pop() or String())`, with `tmp` a list some function returned, freed the string
with `tmp`'s region while `names` still held it. A function builds what it returns, elements and
all, where the caller keeps the result; the region check took a list's elements to be only what
this body stored in it (T-0392), so it saw nothing leave.

The rule is turned round: everything in a local is in the local's regions, unless the local is a
container made empty here, whose region has only its array. The clauses `in x@home` and `sends`
are also read against what the argument refers to, as the walk knows it, where they were read
against how the argument was written, so an element reached by `for &mut e in xs` or through a
`Box` counts.

The first version of the rule also asked of a call lent `&mut` something that owns no memory, a
random number generator, and cost the roguelike's level drafts their region. The corpus's own
test, that the check refuses nothing the proposer places, found it. With that fixed no program's
placement changed, so the proposer was left alone: the shapes that are now refused are on the
heap, and `taken_from_regions`, where they all are, is the one program that test lets off.

## `return x.clone()` is a copy (T-0895; 2026-12-22)

The placement fuzzer, run for T-0784, found a leak that was not T-0784's and was in 0.4: a
returned local is a move, and the walks that know it did not look for the mark that says this read
of the local is a clone. So the copy went to the heap while the caller was told that all of the
result was in its region, and skipped the drop. With the mark asked for, the copy is placed in the
result like any other (T-0140), and a function may return a clone of what it was given by value.

## What a function keeps where no clause can say (T-0997; 2026-12-24)

`shelve(p)`, in a function whose clause says `-> Loud in p@home`, puts `p` in a static behind a lock when
it does not return it. The caller read the clause, built `p` in the region of a block, and the static's
value was gone with it. The random programs found it (seed 21114); it is as old as clauses.

A clause cannot say it, and asking for a new one would be a rule for every program about something a
caller has no use for. So the compiler works it out, as it does what stays in a call (T-0142): which of a
function's inputs may leave for a static, a thread, a channel or an `Rc`. A call through a trait, a base or
a function value takes the sum over every body it may run. That needs the whole program, which the
placements already read, and is written in what a rebuild compares.

The first version sent too much to the heap, and only a comparison of every program's placements between
the two compilers showed it: a comparison with `none`, an `Rc` handed over by value, and any call given a
function each counted as a way out, and the roguelike's whole `World` went with them. After that one call in
324 programs moved, and rightly: `out.add(…)` puts its text in an `Rc`.

An `Rc`'s value was the last road. `if let &mut b = h.r` binds a view into the value a hidden handle holds,
whose root the walk took for one of the body's own locals. The handle's type says otherwise.

## An element a `for` takes out of an array (T-1068; 2026-12-24)

The random programs, run by the Cranelift work to compare the two backends, crashed both. `for e in v` over an
array moves each element out, and the region walk bound `e` as a value in no region at all, so nothing
stopped a text of the function's own region from going behind a lock. The binding now carries what the array
did.

## The default of a type parameter (T-1170; 2026-12-26)

Two halves of the compiler each have a list of what builds a value: the one that proposes where it goes, and the walk that checks it.
`let x: T` was added to the first for `take` (T-0566) and not to the second, which refuses what it has not seen. That is the safe way
round, so nothing broke, and a refused placement is only the heap: it took a `#[no_heap]` function over an `i32` to be noticed.

## A text given to a view struct (T-1435; 2026-12-29)

A function that is lent a list builds what it puts there where the list lives, and it did not when the list was lent to a view struct first. The first try asked which of the function's inputs the list was under, from the
arguments the view struct was made of. That was not needed: the allocator is read through the view struct as the text is made, so it is that of the list the call then puts it in, whichever that is. What had to be asked is
whether the list is the caller's at all, and whether making the text could give the view struct another.

## A region lost a little of each block it used again (T-1546; 2026-12-29)

A measurement of something else. Before texts pushed through a reference were built in their list's region (T-1547), a program that refills such a list a million times was timed, for what it would cost in memory: 263 MiB for 4. The
same list named directly, as it had been placed since 0.4, did it too, and no program in the repository did: the bench suite's regions end, and the test of a long-lived one freed boxes of one size, which fit each other exactly.

Each reuse of a freed block lost what it had over, and since a block is freed by the size it was asked for, nothing later could know. The fix is what any allocator does, split and join, and the question was only when: the
bump that is nearly every allocation is as it was, and joining waits until the region would grow while half of it is free. So `json`, which frees 680 thousand small blocks and reuses few, never does it.

## A list reached by a reference (T-1547; 2026-12-29)

T-1435 was one text in one test. The question it answers, whether the home read as the text is made is that of the list the push finds, has the same answer for a `&mut` and for a plain index, and those are how a game reaches
nearly every list it has. They were never on a list of heap sites because the count of T-0398 is made on our own programs, written by those who know what goes where.

## `map`, `filter` and `indexed` chain (T-1385; 2027-01-01)

`xs.filter(f).map(g)`, r552. The adaptors are `Iterable` where what they hold can be cloned, their `iter()` a clone. An inherited method whose
result is a type around `Self` is made per call rather than per instance, or a `Filter` would ask for a `Filter<Filter<…>>` without end. And the
reference check no longer imagines, for a `view fn` in a result tied to a list, a closure that captured something in that list: none such can be returned.

## A generic `for` over a `Filter` took twenty seconds to check (T-1630; 2027-01-01)

CI's mutation fuzzer would have found it, at whichever seed picked the program of T-1385. The reference checker's answer to "what may a method leave where" followed each view
once for each slot that held it, and the slots of a chain all hold the same ones. Following each once gives the same answer, twenty to forty times sooner. Three adaptors in a row in a generic function
are slow for a reason that is not repetition, so T-1631 is open for them.

## A chain in a generic function was refused, or had no answer (T-1631; 2027-01-01)

Filed for its time, and the time was the smaller half. With a limit of ten seconds taken off, the long chains came out refused: a `Filter<I>` holds an `I`, which may hold anything, so the function it keeps beside the `I` was taken for one that may
view the `Filter` itself, and the next step made that a temporary. What a type parameter's value holds is now counted in that value, and the time was cut by making what the caller's functions captured one place, not one for each order of their types.

The first half says that a function value's maker matters, and not only what it captured, so it was attacked before it was committed, and what fell was something else: a closure could leave its maker altogether (T-1633 below). That
landed first. Two more things were found by the same programs, both right programs refused, and filed: T-1634 and T-1635.

## A closure that captured something left the function that made it (T-1633; 2027-01-01)

Found by the programs written to attack T-1631, which a claim in `soundness-ties.md` rests on: "one that captured anything is never returned". Nothing asked it. The first reference checker had refused it by
accident, since it takes a closure for a place of its own, and when the second one came to decide (T-1452, after 0.6) what it knew of a closure was what it captured, and `self` outlives the call.

So the lowering now says where a closure keeps what it captured, as a name that ends with the function. It is no thing with a type or a size, and only the check reads it. It had to end on every way out, and after the loop for a pass
of a `parallel for`, which in C is a function of its own. The same attack as a family of `fuzz_closures` found both.

## A shared region has lanes once threads wait for it (T-1632; 2027-01-01)

T-0521 left lanes for a program that showed the need. The program came from a question about merging results: the same work was six times slower in a shared region than in C++'s shape of it. Three things were learnt on the way:

- The padding tried first, for lanes written by two cores at once, changed nothing and was taken out. What looked like false sharing was the machine still being busy from the run before.
- Counting the waits costs nothing where nobody waits, since a lock that is free is taken without a count. So no region pays for lanes it does not need, and no program has to ask for them.
- The test for blocks that cross lanes grew without end, and so did the old region on the same program. Its classes were one for each power of two, and a block given to a smaller request came back as one.

## A map is no global of C's (T-1649; 2027-01-01)

`HashMap`'s `merge` (T-0443) is the first of `std`'s generic functions to call a method of its `T` while it has a `&mut` into itself, and over
a C library with a struct among its globals it was refused, in `std`: a type with a `T` in it was taken to be anything, the library's struct too. Only
a `T` alone may be that. The suite said so, and the tests of T-0443 had not, as none has such a library.
