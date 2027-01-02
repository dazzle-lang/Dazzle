# M19: Threads

The 0.3 milestone for threads (spec §19, §22). Newest first.

## Closures (§7.8, D-0112, T-0259; 2026-12-06)

`fn(a, b) { … }` is built end to end: parsed, formatted, checked, owned, tied, placed,
lowered to C and shown in the editor. Asked for to write a parallel loop's body inline, it
landed after `for` over a parallel iterator had taken that job, so its first use is
`List::sort_by`, which now takes a `view fn(&T, &T) -> bool`.

**The HIR.** A closure is a body of its own, nested in the one it is written in
(`Body.closures`, owned by `BodyOwner::Closure { parent, index }`), so every walk that takes
a body takes a closure's unchanged; the ones that walk a whole module recurse
(`Hir::bodies_and_closures`, `Body::with_closures`). Its parameters are its captures first,
then the ones it declares (`Body.captures` counts the first), each capture a `&T` or
`&mut T` of what it names, and a use of it in the body is `Deref(Local(cap))`. The parent
holds `ExprKind::Closure { index, env }`, `env` one `Ref` per capture, so the ownership walk,
ties and placement see the closure's value as an aggregate of references, as they see a
view struct, and the rules for a view hold of it with no code of their own: it is not
stored outside a view, not returned past what it captured (`DZ0413`), and a kill of what it
captured ends it (`DZ0420`, through `sort_by`'s `kills self@items` when the closure reads the
list).

**Captures from use.** At a closure the checker shadows every name in sight with
`Slot::Capture(k)` in a fresh base scope, and makes a capture's parameter the first time the
body names it (`capture_local`), which `Mark` and `rollback` undo with the rest of a
speculative check. A write marks it `&mut`: `place_mutability` sees the capture slot, and
answers with the outer binding's mutability, so writing a capture of a `let` is `DZ0507` as
writing the `let` is. `receiver_mutable`, which only asks, sets `asking_mutability` so a
method call that turns out to take `&self` captures `&`. `settle_captures` gives each
capture its type and moves the captures to the front once the body is checked. A field of
`self`, named bare in a method, is captured as any name is.

**Types.** Parameter types come from what is written, else the expected `view fn` type;
with neither, `DZ0910`, and the result is the error type, so nothing after it cascades.
`Ty::Fn` gained `view`; a plain `fn` converts to a `view fn`, never the other way
(`DZ0501`). The closure's kills are its type's clause (`Body.closure_kills`): `ties` builds
its signature from its parameters with that clause, and reports a kill of a capture as
`DZ0438` and a kill through its own parameters beyond the clause as `DZ0568`. `points()`, in
the checker's ties and in flow's, counts a `view fn` as a reference, which is what made the
`sort_by` case above an error.

**C.** A `view fn` is `dz_view_fn { code, env }`, `env` an array of `void*` made in place
(`(void*[n]){ &a, &b }`); a closure is a `static` C function taking `void* dz_env` first and
reading each capture from it, lifted out of the function it is written in
(`Lower.lifted`, named `<fn>__closureN`). One that captures nothing takes no `dz_env`. A
closure whose result is placed takes the placement parameter as a function does. A plain
function given where a `view fn` is wanted is wrapped with a `NULL` env. Warning-clean on
gcc and clang.

**Editor.** Hover on a closure shows its type and its captures ("captures `&mut total`"), and
on a captured name inside it, the binding around the closure. `dz fmt` keeps a closure of
one short statement on one line.

**Not in it.** A function type's `!->` is parsed and dropped, so no closure is fallible
(T-0431); a type parameter is not inferred from a closure's result, which iterator `map`
and `filter` need (T-0432). A closure's `#[main_thread]` needs are counted as its parent's.

**Tests.** `tests/run/closures` (captures read and written, nested closures, a closure in a
generic function, fields of `self`, a `String` result, a closure killing through its own
parameter, `sort_by`); nine `tests/errors/closure_*.dz`, one per mistake; `typed/` and
`typeerrors/` a case each; the feature matrix a construct and a mistake; two `dz_lsp` hover
tests; the parser and formatter corpora.

## A function type says `lends` (D-0129, r169), and clauses no longer dropped (T-0300; 2026-11-29)

`fn(…) … lends w` is parsed, formatted and lowered into `FnKills::Known`, where `within`
now asks `lends_within`. `fn_type_sig` carries it, so the ownership walk lends and keeps
apart through a value as through a name, and placement walks a body that calls such a
value. DZ0428 moved from making the value to storing it where the type allows less.

Adding it showed that clauses were dropped wherever the checker compared types with `==`,
which leaves them out. `same_clauses` now asks wherever two types must be the same one
(T-0300 lists the places), and type names print a function type's clauses, so a mismatch
no longer reads `expected X, found X`.

## A query that splits, and what stands between it and the proof (2026-11-29)

The bench ECS's `Query` and `Query2` implement `ParallelIterate` (`libs/ecs/src/query.dz`):
`passes` counts rows of the storage walked, and each part seeks within its own rows, under
`unsafe`, as `SliceIterMut::part` does. A row is one entity, so two parts hand out no
component in common. `Query` gained an `end` of its own for it. A part may hand out fewer
items than its rows, which the emitted loop already allowed (it walks a part until `valid`
is false); `tests/run/parallel_for` now has such an iterator.

`main.dz` is unchanged, so the benchmark is still serial against C++ and Rust. A scratch copy
with `movement` in a `parallel for`, called by name instead of registered, gave the serial
checksum on clang++ and g++ and no ThreadSanitizer report, and ran no faster. What stands
between this and the proof is the user's to decide: T-0294 (a registered system cannot
`lends`), T-0295 (the quadratic systems write other units). Also found: `Once` and the
channel the criterion names had no task (T-0296), T-0297 and T-0298.

## The ECS battle's ownership check, 360 ms to 46 (2026-11-28)

The benchmark run that added Rust found the ECS's ownership check five times slower than at
519eb50, and placement four. callgrind: `derived_from`, which `Send` and `Share` ask for each
struct with a `virtual` method (§22.2), read every signature in the program each time, and the
ECS's storages sit behind an abstract base since `TypeMap` (T-0246). The ties check reaches it
through `elements_in`, which it asks for every path it normalises.

Both are now answered once: `sigs::Sigs` keeps a base-to-derived index that any change drops
(the map is private to it, so none can go round), and `ElementsCache` keeps `elements_in`'s
answers once the checker has handed the table on. Ownership 46 ms and placement 14, below
the 73 and 20 of before. All 147 test and benchmark projects check and generate C++ byte
for byte as before.

## `kills` through views, and a rotted fuzzer (r166; 2026-11-28)

Found teaching `tools/fuzz_ties.py` ties per type and attacking parts with placement. Both
are older than threads and in no way about them.

- **A view taken by value hid every kill.** A body's kills were reported only for `&mut`
  and pointer parameters, so `fn grow(w: Write)` could free memory `w` viewed and declare
  nothing (and no clause could have: DZ0564). Now a kill whose path goes through a pointing
  field of a view parameter is the caller's (`ends_viewed`), which refuses it, since no
  clause can say it.
- **A clause through a view's field ended nothing the caller held**: `kills w.items[*]…`
  was applied to `w`, not to what `w.items` views. `viewed_through` follows it, through
  copies of the view, optionals and views of views. Through a `&`/`&mut` field the rest of
  the path follows; through a slice the whole variable ends, since a slice is filed under
  its list's storage and the elements elsewhere.
- **`fuzz_ties.py` had rotted**: `move(x)`, a private `World()`, `let rb = ra` sharing an
  `Rc`, and `iter()` without `mut` meant much of each batch never reached the ties check, and
  CI passed. Both fuzzers now fail when more than one case in fifty is the generator's own
  mistake. It writes a keyed store, a pack query and views over lists now.

## Attacking ties per type, the query and `Send` (r165; 2026-11-28)

Asked by the user after r164. Hand-written programs that should be refused, each run where
accepted. Seven were accepted that should not have been.

- **A body was held to `@[T]` as to "any element".** A result or a kill naming one type's
  part could be any part, any element, or `U`'s: two races and two uses after free in safe
  code, all four pushed with `ref` parameters (7a848ff). The checks that hold a body to its
  signature now use `Place::contains`, which asks for the same keys; `Index::Generic` is a
  key not yet a type, apart from nothing and matched only by itself.
- **A tie over two types' parts** (a use after free pushed with the query, 7e7e367) was
  rewritten into the first part, so a kill of the other missed it. Not rewritten now, and refused where declared.
- **A pattern over a pack moved an outer value once in the check and once per type in the
  program**: wrong answers, not unsafety. Checked as a loop body is.
- **A `Box` of a base with a `virtual` method was `Send` by the base's fields alone**, so an
  `Rc` or a raw pointer in a derived struct crossed to a thread. Older than §22.8
  (`TypeTable::derived_from`). The query's access analysis treats such a base as holding
  anything. Requiring every inheriting struct is the conservative rule; a narrower one would
  have to follow which were boxed.

Held, and tested by the same attacks: a write through `&Query`, an override killing another
type's part, a `Self` key, a reference parameter's `in`, a covering tie with one part reset.

`tools/fuzz_parallel.py` writes queries too now, one case in four: seeds 2 to 6, 600 cases
each, no accepted case raced. Its `--refused` builds no longer include DZ0433 cases, which
the type checker refuses, so the build stopped without a message (older than this).

Filed: T-0284 (a keyed clause through a function value is refused), T-0285 (a part's errors
do not name the type).

## One query for any number of types (§22.8, T-0282, D-0124; 2026-11-28)

`examples/ecs` now has one `Query<view ..A: Access>`, asked as
`world.query<&mut Position, &Velocity>()`, and runs two systems that both read velocities in
one `parallel` block, clean under ThreadSanitizer with both compilers. No `unsafe` in it.

Three language changes (r164): `&T`/`&mut T` implement a trait with no `self` method
(`check::reference_impl`; DZ0539 now refuses only pointers, and references with a method);
a pattern repeats over a pack's types alone (`hir::ExprKind::Expand` carries `types`, and
`over` is optional); a tie repeats over them (`normalize_each`, `CallEffects::result_paths`).
`ref` packs, first thought needed, are not: the impls already say which is which.

**Gaps found and fixed on the way.** `..P::Item` did not name a pack. A tuple typed `(..R)`
was not walked, and monomorphization copied a pattern's types from the tuple's element types
rather than the pack's. A bounded pack implementation never applied, since its bounds were
asked of the tuple of types. A pattern's element was a local of its own to the ties walk, so
a view through it "died as the function returns". A path stopped at a type's part. A tie
naming a type's path never matched it, since the match compared the place with keys removed.

**A hole of my own, caught by a test.** A repeated tie's result kept only its first place:
the places were zipped with the paths as written, one to one. A `parallel` block writing a
component beside a call reading it was accepted. Now each place records its path
(`tests/errors/parallel_query_reads_what_another_writes.dz`).

**Access from what a view holds** (`dz_flow/src/ties/access.rs`). A view given by value
writes a type's part unless nothing it holds can reach that type mutably, and nothing mutable
it holds may contain it or be contained by it. Type erasure (a trait value, a `TypeMap`,
an opaque C++ type) and a user's raw pointer count as able to; a `std` container's own
pointers and allocator do not.

**Rough edges.** A part is spelled `w.m_sets.m_entries[*]` in DZ0424, which does not say
which component. A tie listing several types' paths merges them as any tie does, so
`examples/ecs`'s `World` declares one per pool and its `spawn` names all of them.

## `ref` parameters and ties per type (§22.8, T-0011; 2026-11-28)

The language half of §22.8, without the query itself (T-0282).

**`ref A`** is a view parameter that takes only a `&T` or a `&mut T`. It is bound by `std`'s
private `Reference` trait without saying so, which gives it `A::Target` through the existing
projection machinery: the checker implements `Reference` for every reference and projects
`Target` to the pointee, so `hand_out<&mut Position>` is checked as returning a `&mut
Position`. A program can neither name nor implement the trait, as D-0096 wanted ("no trait and
no impl are written"); a `ref` parameter given a value is DZ0531 with its own message, and
`T::Target` on a plain parameter suggests `ref T`. The one rule it adds to `assignable`: a
`&mut A::Target` is an `A`, so a body checked once hands out the writable reference and each
instance gets what it asked for.

**`tie @[T] = path`** declares one tie per type, and a keyed step, `@[X]` or `[X]`, names one
type's part. The checker lowers each key's type where it is written, into `FnSig::tie_keys`
for a clause and `TieSig::keys` for a keyed tie (with the tie's key as a parameter), so a call's
substitution keys a generic method's `@[A::Target]` by what it chose. To `dz_flow` a concrete
key is an element index no other key has (`Index::Type`, a hash of the type printed in full),
and an abstract one is any element, so `@[A::Target]` beside `@[B::Target]` in a generic body
overlaps, as §22.8 says. A keyed tie is kept out of `StructSig::ties`, where an unnamed tie
means `[*]`. `TypeMap` declares `tie @[T] = m_entries[T]@value`, and its `get<T>` and
`get_mut<T>` are in `self@[T]`; `@values` stays, so `insert` still ends every view.

Stage 3 stopped at a decision: a `Query` with raw pointers to its sets is not `Send`, and only
`std` may vouch for one, so where the query lives is the user's call (T-0282).

**Reads shared, with no language change.** Working out the user's option D (a tied raw pointer
crossing as a reference) showed that read-sharing needs no raw pointers. A world can hand out a
`Read<T>` holding a `&List<T>` and a `Write<T>` holding a `&mut List<T>`, each a view struct
`in self@[List<T>]`, and §22.2's rules for references already make the first `Share` and the
second `Send`. `record_parallel` already counts a `Share` view as a read. So two calls that
read one type's part and each write their own run together (`tests/run/shared_reads`), and a
part written by one call and read by another is refused (`parallel_read_while_written.dz`).
What a raw-pointer `Query<A, B>` adds over this is only the one type that holds both, and that
type could never share a read, since its body may write through a `^mut` whatever `A` is.

**A covering tie no longer merges types' parts.** A world that also declares `tie @sets =
m_sets@items, m_sets@values`, which an `add` must name in its `kills`, refused that same
program: `canonicalize_with` rewrites a path under a tie's later path to its first, and gives
up an element's index on the way, as it should for `xs[3]`. A type's key went with it, so
every type's part became `w@sets`. Keeping the key as an element under the rewritten place was
not enough: `List`'s own `tie [*]` rewrite then lifted it out of `m_data`'s storage, outside
the kill of `@sets`, and a view held across `add` was accepted. Now a key that a rewrite would
drop becomes `Step::Part(key)`, "somewhere under here, in that type's part". It aliases
anything except another type's part, and no `[*]` pattern matches it, so the kill still ends
it (`keyed_view_across_covering_kill.dz`).

## A guard on an `Rc` only where the handle may be replaced (T-0002; 2026-11-28)

`if let &t = h` and `h or …` on an `Rc` took a strong `Rc` of their own for as long as `t`
could be used, so the value could not be freed under it (§14.5): two count changes every time,
atomic since T-0266 in any program that runs anything in parallel. A draw loop over sprites
paid them per sprite per frame. Now the guard is a C++ reference to the handle,
`auto&& _guard = s.texture;`, wherever nothing can replace the handle while `t` is used, and
the handle's own count keeps the value alive. A `Weak` keeps its guard, since it holds no
strong count.

The ties walk watches each guard on an `Rc` until its `if let` ends (a C++ block of its own)
or, for an `or`, its block ends, and keeps it on a write at or above the handle's place, a
move, a kill, a `&mut` that reaches it given to a call, an `unsafe` block, or a loss of track.
`dz_cpp` asks `dz_flow::ties::unguarded` per body, as it asks `loop_views`.

The proposal had the call case answered by `kills` clauses: a call can drop the value only
through a place its clause names. Writing it found that replacing an `Rc` kills nothing the
ties check follows, since the guard is what keeps a view of the value valid, so a function
that nulls a sprite's texture through `&mut` has no clause, and must not have one (DZ0416).
Any `&mut` that reaches the handle keeps the guard instead. Two more had to be found by
running it: a write through `t`, `t.width = 64`, is modelled under the handle's place and must
not count, and an `if let`'s watch has to end with the `if let`, not with the block around it,
or a second `if let` on the same handle later in `main` kept the first one's guard.

`tests/run/rc_guards` has three functions that take no guard and five that must, with their
drops printed; `a_guard_is_left_out_only_where_nothing_replaces_the_handle` checks which on
the C++.

Measured against `02e8ac6`: a draw loop of 1,000 sprites over ten shared `Rc<Texture>`s, run
2,000 times in a program with a `parallel for` (atomic counts), clang++ `--release`, went from
64.1 M to 21.1 M instructions (callgrind), −67%.

## The aliasing matrix widened, and a fuzzer for threads (T-0276, T-0277; 2026-11-28)

**The matrix** (`crates/dz_driver/tests/aliasing.rs`) took its second argument from nine kinds
of place instead of one (a list, a slice, an `Rc`, a `Weak`, a `Box`, an array, a struct, a
tuple, a view struct) and grew from 80 cases to 465: 31 pairs against 15 uses, the new uses a
method's receiver, a generic callee, a function value, a function passing its parameters on
to one that `lends`, and a block or a loop inside a block's call. Its first run failed 81 of
them, most from four holes, each safe code that read freed memory or raced:

- **A slice beside its list.** `grow(&mut xs, &xs[0..1])` was accepted, and read freed
  memory under AddressSanitizer once the push moved the items. The checker writes an argument
  of `&T` where a `T` is wanted as `*&x`, and for a slice the ties walk's `Deref` kept where the
  slice was, not what it viewed. `Ref` now records what a view it refers to views
  (`Analysis::pointees`), and `Deref` of it keeps that.
- **A view struct beside what it views.** `&look` of `Look(&xs)` stood for the local `look`.
  A `&` of a place that is itself a view now stands for what it views too; a `&mut` of one
  does not yet, which nothing in the matrix needed.
- **A `parallel for` reading its container by another name.** `dz_check` compares what a
  pass reads with the loop's subject by local, so `let r = &mut xs` looped over while the body
  read `xs` raced under ThreadSanitizer, as did a `Box`'s value looped over beside the `Box`,
  and a view of the list. The ties walk now keeps, for each `parallel for`, the outside locals
  its body reads and what each reaches (a plain local's place, what a reference or view in
  one points at), and refuses one that meets the container whose elements are written
  (DZ0433, `pass_alias_reads`). The subject's own local stays `dz_check`'s, which tells its
  fields apart; this check is coarser, so it reads a local as the whole of it.
- **A tuple's part as a subject**, `t.0`: `field_path` had no `TupleIndex` arm.

The rest were the harness's own (a one-letter placeholder replaced inside `Box`) and one false
refusal, T-0281: `ys[0..1]` of a writable list is always `cut_mut`, so two calls reading it in
one block conflict. It is in `KNOWN`.

**The fuzzer**, `tools/fuzz_parallel.py`, is `fuzz_ties.py`'s shape for §22 under
ThreadSanitizer. Each case writes a list on other threads, by a `parallel for` or a block's
call, in place or in a function that `lends`, while reading a place that may be it; an accepted
case that races is a hole. A batch is checked until no case in it is refused, since some of
§22's checks are the type checker's and one refusal there stops the ownership checks for the
whole module. Its first runs found three more holes, all fixed:

- **A slice of a `List` as a loop's subject**, `parallel for &mut x in ls[i][0..N]` while
  the body reads `ls`: the slice is a call of `cut_mut`, which `field_path` did not see
  through (`sliced_receiver`).
- **A slice of the list held in a local**, `let sl = xs[0..N]` read in a loop over `xs`: the
  passes write `xs[*]`, while the slice views `xs`'s items, `xs.m_data` and its storage, and
  neither place covers the other. A read is now compared with the container whose elements are
  written, `xs`, not with the elements.
- **A tuple's part through a reference**, `let r = &mut t.0` looped over while the body reads
  `t.0`: a tuple's part reads its tuple straight from the walk's state, not through the
  `Local` arm where a pass's reads were kept, so the read was never seen (`pass_read`, which
  both now call).

CI's `tsan` job runs seed 1 (120 cases) on both compilers beside the threaded programs.

**T-0281, the one false refusal the matrix left**, turned out not to be a language question.
`&ys[0..1]` of a writable list is a `&mut []i32`, made on the block's thread before any call
starts; given to a `&[]i32` parameter the call only reads it. The conflict check took the
argument's type for what the call does, and now takes a read-only parameter as a read
(`record_parallel`). With the last hole fixed, seeds 3, 7, 11 and 13 of the fuzzer, on both
compilers and with regions on and off, ran clean (827 accepted cases), and seed 21 again after
this fix (203).

## ThreadSanitizer blocks `master` (T-0248; 2026-11-28)

The `tsan` job was written on 2026-11-27 with nowhere to run it but CI, so it went in as
`continue-on-error`. It ran green on clang++ and g++ on four `master` runs in a row
(`76ae1aa` to `bf9fdc9`): every threaded `tests/run` program with regions on, off and with
`--track-memory`, and `examples/ecs`, with no report to fix. Now it fails the run like any
other job, so a data race in a threaded program turns `master` red. The other half of
§22's evidence, programs nobody wrote by hand under the same sanitizer, is T-0277.

## A method is a value (T-0261, r162; 2026-11-28)

`Counter::add` passed the checker as an error node with no diagnostic, since `assoc_item`
knew variants and constants only, and codegen then stopped with DZ0804. The user chose to
make it work, as in Rust. The checker's `method_value` builds a `MethodItem`, typed as the
function type with the receiver first (`&mut Owner` or `&Owner`, as `takes_self` says). It
carries the method's `kills`, `sends` and results, so storing one is checked as storing a
function is (DZ0568, DZ0584). `dz_mono` counts it as a call: `called_methods` for a generic
type's member, which an instance emits only if it is named, and `want_method` for a generic
method's instance. `Emitter::method_value` writes `+[](Counter& a0, int32_t a1) -> void {
return ::dz::rt::obj(a0).add(a1); }`, which a C++ function pointer converts from. A method
that takes a result placement is given the function type's, or the heap.

A gap found on the way: `assignable` compared a function type's parameters one way only,
so a function taking `&mut Counter` was accepted as a `fn(&Counter)`. A call through the
value would write through a shared reference, and the C++ build failed on it as a compiler
bug. Parameters now match both ways.

## A leaked Rc cycle is named as one (D-0122, r161; 2026-11-28)

The user chose Rust's answer to `Rc` cycles: they leak, which is safe. What a debug build
adds is the report. `Rc(…)` marks its block in the tracker (`track_rc_block`, and
`Allocation::rc`). At exit, `Tracker::report_cycles` takes every leaked `Rc` block that
reaches itself through `reach`, the conservative word scan `check_trusted` already used. It
groups the blocks that reach each other, prints each by the line that made it, with the hint
to make a link a `Weak`, and leaves those blocks out of the plain `leak:` lines that follow.
The marking is inside `#if TRACK_MEMORY`, so an untracked build has none of it.

Test: `a_leaked_rc_cycle_is_named_as_one` in `crates/dz/tests/run.rs` builds a two-node
list with an `Rc` back link, which is reported as a cycle with both lines, and the same list
with a `Weak` one, which leaks nothing.

## Safe code the check cannot follow is refused (T-0275, r160; 2026-11-28)

The backstop T-0275 asked for. Every `unchecked` and `incomplete` the ties walk records
also goes through `Analysis::refusable`, which keeps it in `BodyAnalysis::unfollowed`
unless it is inside `unsafe` or at a call to C or C++. `report.rs` reports those as DZ0436,
except in `std`'s bodies (§1.1 trusts them) and where another error already covers the same
place. That keeps one diagnostic per position: an untied return is DZ0419, a view of a
temporary DZ0407.

Turning it on showed shapes the corpus survey had not reached, in `tests/flow` and `std`.
All were modeled instead of refused: a view struct's view field, a view struct's
constructor given two views, an `in` with a literal root, a kill through a temporary, and
an allocator's raw pointer. One was a real hole in `std`: `split`'s `Split` keeps the
separator, and the signature said `in self`, so a separator that grew under a live split
was read after it was freed. It is `in (self, separator)` now.

`Error{}` and `SourceLocation{}`, which the checker turned into an error node with no
message and codegen then reported as "the compiler lost track of this expression"
(DZ0804), are now a checker error, DZ0905, with the way to build each.

## No give-up left in safe code (T-0275; 2026-11-28)

The last ten places the survey found in safe code are modeled. That leaves only C calls
and `unsafe` code, which §1.1 already puts outside the promise.

- **`m_books[i]` in a struct that renames the list's tie** lost every view. `index`'s result
  is spelt by the canonical tie, `self@items`, and the call compared it with the receiver
  as written, `self.m_books`, so none matched and all were dropped. That was a third real
  hole: a title kept across `m_books.push(…)` was accepted. Both sides are compared
  canonically now, and a result nothing covers keeps its views rather than losing them.
- **"Holds nothing that dies" now means owning nothing too.** A call whose signature's
  result holds no view is exact, but only when its type needs no drop. Every expression's
  value is checked for this once, at the end of `expr`. Without it, `format!(…)`'s
  `String` read as static, and so did a loop over its words.
- **Loops over temporaries** cover iterators of a temporary too: `over_temporary` walks
  the receivers, through the `&` and `*` a method call takes, down to a call, an intrinsic
  or a `format!` whose value owns memory. So do temporary iterators that own their items.
- **A reference to a temporary that holds nothing** holds nothing either. Plain-`T` tuple
  parts of an exact tuple are exact.

Tests: `tests/flow/index_through_tie.dz` (new), and `loop_over_temporary.dz` with the
`format!` case.

## What the ownership analysis gave up on, modeled (T-0275, r159; 2026-11-27)

T-0275 found that the ties analysis records where it cannot follow a view and nothing
reports it, so a program there was accepted unchecked. The user's call: model the cases, so
correct code keeps compiling, and refuse only what is unsafe. A survey reported every
give-up as a warning over the corpus and the examples: 155 places in safe code at the start.

- **`Error` and `SourceLocation`** had no field list in the analysis (34 places). Their
  fields hold numbers and static text, so a read of one is now known to hold nothing that
  dies. On the way the survey found a real use after free. `k.message = s.as_str()`, then
  `return k`, printed the bytes of the next allocation, since an error is carried up
  past the `String` it viewed. A message is static text now (r159, §9.2): a literal, a
  `const`, a `const &str` or another error's message, and DZ0435 refuses anything else.
  `error(code, "{}", text)` copies the text, as it always did.
- **Arrays, struct literals and union payloads** held none of their parts' views (47
  places). A read of `parts[0]` from `[s.as_str(), "x"]`, or of a view struct's field,
  after `s` grew, was accepted. They now hold the union of their parts' views
  (`Analysis::aggregate`).
- **A plain `T` counted as a possible view** in three places: a call's result
  (`ReturnTie::Unknown` for `pop() -> T?`), a binding, and `or` on an optional. D-0093 says a
  plain `T` never is one, only a `view T` is, so they ask `holds_view(…, false)` now
  (`Analysis::holds_views`). One `ties.rs` test pinned the old answer and was updated.
- **"Holds nothing" is told apart from "lost"** by `Value::exact`. It is set for literals,
  `const`s, `none`, `typeinfo_of`, aggregates of such parts, and calls whose every view input
  is such, `"a b".split_whitespace()` (`Analysis::static_inputs`). An empty value without it,
  of a type that can hold a view, is still a give-up.
- **Loops.** A by-value `view T` parameter now stands for the caller's memory, so its
  elements are followed (`iterated_view`). A tuple binding is followed as a single one
  is, and a view struct or `view T` element gets the element's views. A loop whose element
  was lost is reported whatever its shape, which showed 18 single-binding loops lost in
  silence.

- **A loop over a temporary container** handed its elements out tied to nothing. `for &s in
  make() { return s.as_str() }` returned text from a list the generated C++ destroys on
  that `return`, a second real use after free. When a `for` walks a container no place holds
  and that owns memory, a view binding now stands for the element itself. A view of it kept
  past the pass, returned say, is one of a local that dies (DZ0413).

What the stricter checking showed in the corpus: `examples/ecs`'s `query2` said its
`Query2` was `in (first@items, second@items)`, but the query holds both pools whole and hands
out their values, which are `@values`. With the struct literal now carrying its views, the
`return` was checked for the first time and refused (DZ0414). The signature is `in (first,
second)` now, as `query`'s elided one already was, and every caller is unchanged.

About ten places in safe code are left, listed in T-0275, along with what is not a hole by
§1.1: C calls, vouched by their recipe, and code inside `unsafe`. Tests:
`tests/flow/error_message_static.dz`, `tests/flow/aggregate_views.dz` and
`tests/flow/loop_over_temporary.dz`. Each has a program that read freed memory, now refused,
beside the correct forms, still accepted.

## `lends` keeps a caller's arguments apart (T-0268, r158; 2026-11-27)

The user's reading of `lends a` was that `a` then could not be given to another parameter as
well; it did not mean that, and `both(&mut xs, &xs)` with a block writing through one and
reading through the other was accepted. Now it does: `lent_apart`, after `invoke`, compares each
lent argument's places with every other argument's, and their `Rc`s with the value it is in, as
the caller's `kills` check does (DZ0420), and refuses the call (DZ0434). It runs after `invoke`
and shares its one-report-per-call guard, so a call a `kills` clause refuses is reported once.

For the check to be worth anything, every parameter parallel code writes has to be in `lends`:
it was only what may grow, so `a: &mut i64` written in a block needed no clause and slipped by.
A second list, `written_on_threads`, records them (from a block's writes, a loop's `&mut`
passes, and a parameter passed on to a function that `lends` it), and the clause check reads
it beside `lent`. Placement reads only `lent`, and `record_lends` now adds to it only where the
callee's `kills` clause covers the lent parameter, since growing kills `@items`: so a function
newly needing `lends` for a plain write moves nothing of its callers' to the heap.
`lends_never_happens.dz` and DZ0426's explanation used `twice(a, b) lends a` with both written,
which now needs `lends a, b`; both use a third parameter written after the block instead.

## A `parallel for` over an element (T-0273; 2026-11-27)

`parallel for &mut x in ls[0] { x += ls[0].len() as i32 }` was accepted: the loop names the
container its passes write as a local and a path of fields (`field_path`), and compares each
place its body reads from outside by that path. `ls[0]` on a `List` is a call of `Index`, which
had no path, so nothing was compared; on an array the built-in index stood for the whole array,
so `grids[0]` beside `grids[1]` was refused instead. The path now has element steps
(`PathStep::Element`, by constant index or any element) through both, and a read is the
largest place it is part of (an index's receiver, like a field's base, is compared through it).
Two cases came off the matrix's `KNOWN`, which now holds only T-0268's.

## A kill beside an `Rc` to the same value (T-0272; 2026-11-27)

A read of freed memory on one thread, found by the aliasing matrix: `keep(&mut v, &rc2)`, where
`v` is the list inside `rc` and `keep` kills its items through the first parameter while
holding a view through the second. A caller keeps an argument a `kills` clause names apart
from the others (DZ0420) by the places each reaches, and an `Rc` argument's place is the
handle's own variable, never the value, which is every `Rc` of its type's (§14.5). Now
`call_inner` hands `invoke` the `Rc` types the receiver and each argument reach
(`handles_of`, from T-0266's `handles_reached`), and a kill in an `Rc`'s value counts any of
them that may hold it, by value too, since the callee can take a view through a handle it is
given. The mirror, a kill through an `Rc` argument beside a view into its value, was already
refused inside the function (DZ0413). Six of the matrix's cases came off `KNOWN`.

## The aliasing matrix (T-0274; 2026-11-27)

Three holes in M19 were each found by a question, "what if I pass the same list twice?", not
by a test: each rule had its tests, and none tried every pair of places against every rule.
`crates/dz_driver/tests/aliasing.rs` does: ten pairs of arguments (one local twice, two
locals, a field twice, two fields, one element twice, two constant elements, `ls[i]` beside
`ls[j]`, the value inside an `Rc` beside its `Rc` or another one, a local beside an `Rc`)
against eight uses (a kill, a kill with a view kept across it, a write that kills nothing, a
block and a loop in place, the same inside a function, and a block that grows), 80 programs
analysed on every core in two seconds.

The first run found two holes besides T-0268, both now tasks: **T-0272**, a read of freed
memory on one thread, since a caller does not count an `Rc` argument as reaching the value
another argument is in (`dz run --track-memory` prints the tracker's poison); and **T-0273**, a
`parallel for` over `ls[0]` that does not see its body reading `ls[0]`. The 20 cases they and
T-0268 cover are in `KNOWN`, held to what they do now, so a fix fails the test until it is
taken off the list.

## `Rc` and `Weak` in parallel code (T-0266, r157; 2026-11-27)

§22.4 had decided that `Rc<T>` and `Weak<T>` cross into a `parallel` block and a `parallel
for`, checked by type, with counts that are atomic only in a program that runs anything at the
same time; the block refused them until the counts were. Now they are, and both cross.

- **One switch, set from the whole program.** `runs_in_parallel` (`dz_check::threads`) is
  true when any body has a `parallel` block, a `parallel for`, or a call of (or names) `spawn`.
  The emitter writes `#define DZ_PARALLEL 1` into `dz_native.h` for such a program, and the
  four `rc_count_*` functions there are atomics under it and plain integers otherwise. The
  header is one of the shared files, so a parallel program's `std` is a second shared copy, keyed
  by its contents like any other (T-0182). A runtime flag set when the first thread starts was
  the alternative, and would have been correct, but every count would have paid a load and a
  branch in a single-threaded program, which §22.4 says pays nothing.
- **The incremental build follows it.** The fact goes into the fingerprint every module's
  record compares (`Facts::templates`), so the first `parallel` in a program, or the last gone,
  emits every module again: `std`'s files and every module holding an `Rc` instance include
  the header. Without it, the new `first_parallel_block` scenario in the edit corpus fails;
  with it, an incremental build equals a clean one.
- **Every `extern fn` shell is now `inline` in `std`'s header**, where it was declared there
  and defined in `std.cpp`. Link-time optimisation inlined it, but a release build falls back
  to none when the linker refuses (clang++ here, on this machine), and then each count would
  have been two calls. `std`'s header already included `dz_native.h`.
- **Freeing is race-free.** The `Rc`s together hold one share of `weak`, given back after the
  value is dropped, as Rust's `Arc` does: whichever of the last `Rc` and the last `Weak` goes
  second frees the block. The old test, `weak == 0 && strong == 0` in both drops, could free
  twice or never on two threads. A `Weak`'s guard takes a count only if it is not zero (a
  compare-and-swap loop). The release is `acq_rel` rather than release plus a fence, which
  ThreadSanitizer (T-0248) does not follow; it is the same instruction on x86.
- **What crosses.** A handle crosses as its value does: `&` asks `Share` of `T`, `&mut` and by
  value ask `Send`. The rule is only for a block's and a loop's crossings
  (`parallel_crossing_blocker`); `spawn`'s bound asks `Send` itself, which a handle is not, so
  `spawn` still refuses one. It is a thread-local flag rather than a parameter so that it
  reaches the bounds of `std`'s `impl<T: Send> Send for List<T>`, asked through `implements`.
- **Between calls.** `record_parallel` adds an access to "every `Rc<T>`" for each handle an
  argument's type reaches, through fields and type arguments (a container's elements are behind
  a raw pointer), written unless the argument is a `&`. Two such accesses meet when their types
  are equal, or one value type inherits the other, or either has a type parameter in it; one
  meets a place rooted where this body's views through such an `Rc` are (`shared_root`).
- **In a loop**, every pass is a call, so a pass given its element as `&mut` or by value is
  given no handle (DZ0599). And a loop whose container is in an `Rc`'s value (`if let &mut bag
  = bags { parallel for &mut x in bag.items { … } }`) must not read another `Rc` of that type
  in its body: the checker's DZ0433 works by local and cannot see it, so the ties walk records
  the handles a loop body reads from outside (`PassFrame`) and reports it as DZ0433.
- **Tests.** `tests/run/parallel_rc` runs thousands of guards on one `Rc` from every core, a
  `Weak` upgraded on a worker, a loop reading handles, and the last `Rc` dropped on a worker; with
  `DZ_PARALLEL` forced to 0 the same program's counts came out between 26 and 324 where 65 is
  right, and the texture was never dropped. It runs the same on g++, clang++ and `cl`. The
  refusals are `tests/errors/parallel_rc_*.dz`, `parallel_for_writes_rc_element.dz` and
  `parallel_for_in_rc_reads_rc.dz`; the valid forms are `typed_parallel_rc` in
  `tests/workspace/typed`.

## Packs completed: patterns, `countof`, packs on types (T-0269, D-0121, r156; 2026-11-26)

The rest of T-0269, with the user's spellings: `..pattern` (the user's "why not simply
`..params`?") and `countof(A)` (not `args.len`: inside a pattern `args` is each element).

- **Patterns.** `..e` where `e` is not a place and names a pack's tuple is checked once with
  that name bound to a local of the pack's *element*, a parameter whose id is the pack's with
  the `ELEMENT` bit set, so its bounds are the pack's with no table. The node is a
  `hir::ExprKind::Expand`; `map_body_types`, the one place a body becomes an instance, turns
  it into an `Expanded` of one copy per element (`copy_tree`), the element local replaced by
  `t.i` and the element's type by the part's. So mono asks for each copy's instances, and the
  emitter writes copies as it writes a spread's elements. A variadic slice's array, whose
  length was unknown, is sized there too. The moves pass moves the tuple only where the
  pattern moves the element. A pattern may hold only what `remap_children` can copy.
- **`..R` in types** is `Ty::Each { pack, ty }`, spliced per part like a pack, and unified
  per element, so `fn(..A?)` solves `A` from `fn(i32?, f64?)`.
- **Packs on types** keep one argument per parameter, the pack's being the tuple of its
  types, so every place that pairs parameters with arguments was already right; only reading
  written arguments, a type's own `Self`, printing (`Symbol::packed`) and the implementation
  matcher (`match_list`) changed.
- **A pack function as a value**: a pack parameter is now one C++ parameter per element, the
  tuple built at the top of the body, and a call passes the tuple literal's elements. The
  function's value type is its parameters with the pack spliced.
- **Mixed spreads**: `..t` of `(i32, ..A, bool)` is a `Spread` over a run `from..to` (ends
  counted from either side, `TupleEnd`), the first run taking the tuple and the others
  `SpreadRest`s of it, so flow sees one move.
- **Tuples of any length**: the runtime nests past sixteen (`more`), and `tuple_member` and
  `tuple_braces` write the path and the braces; DZ0904 is retired. `leave_empty` had reset
  only four elements, from before tuples of five existed; it resets all now.
- **Found, not fixed:** T-0270, fifteen `+` in a row overflow the checker's stack in a debug
  build; T-0271, an implementation generic only through its trait's arguments emits broken
  C++. Both predate packs.
- **Tests.** `tests/run/pack_types`, `tests/run/pack_patterns`, more of `tests/run/packs`;
  the `typed`/`typeerrors` pair.

## Type parameter packs, and `spawn` of any number of arguments (T-0269, D-0121, r155; 2026-11-26)

`spawn!` was next. The user asked why a macro was needed at all, and chose C++'s parameter
packs instead: `spawn<..A: Send>(entry: fn(..A), args: ..A)` is a plain generic function, so
the macro D-0117 could not write (an expression macro declares no struct) is never needed.
Spec §8.7 is new.

- **The representation.** A pack is a `ty::Param` with `pack` set, standing only as an
  element of a list (a tuple's parts, a function type's parameters), and it is solved to the
  `Ty::Tuple` of its types, which `substitute` splices into the list: `fn(..A)` with `A` the
  pack `i32, f64` is `fn(i32, f64)`. So monomorphization needed nothing new, and each pack a
  call gives is its own instance, mangled as its tuple.
- **The call.** As a variadic slice parameter is given one array, a pack parameter is given
  one tuple literal of the arguments (`check/packs.rs`), so nothing past checking sees a
  variable count. A spread of a tuple of known types becomes its elements, `t.0`, `t.1`, …,
  each an argument, moved as a field of a local is. Only a pack's own tuple stays a
  `hir::ExprKind::Spread`: one entry, standing in an argument list exactly where the
  parameter list has its `..A`, so flow and ties still see one argument per parameter. The
  moves pass moves its operand, and flow, ties, placement and release see through it.
- **C++.** A spread is its elements, `t.v0, ::dz::rt::mv(t.v1)`, written into the call;
  `emit_args` never holds one in a temporary, which would hold only the first element, and
  leaves an empty one out, with a `(void)t;` so an empty pack's instance does not warn. The
  runtime's `Tuple` was spelled out up to four elements; it now goes to sixteen, and the
  checker refuses a longer tuple (DZ0904) rather than let it reach C++.
- **Diagnostics.** DZ05xx is full, so the type checker continues in DZ09xx: DZ0901 (where a
  pack is declared), DZ0902 (a pack used as one type), DZ0903 (a spread that cannot be one),
  DZ0904 (a tuple too long). A pack that fails its bound makes every list it stands in the
  error type, so the refusal is not followed by a mismatch.
- **Not done**, in T-0269: a pack on a struct (`Query<..C>`), a pack's length, an expression
  repeated per element, a pack function as a value.
- **Tests.** `tests/run/packs` (inference, written type arguments, an empty pack, forwarding,
  keeping and moving a pack's tuple, spreads of tuples of known types), `tests/run/threads`
  (`spawn` of three arguments and of none), the `typed`/`typeerrors` pair, four
  `tests/errors/pack_*.dz`, the parse and fmt corpora, and `dz explain` for each new code.

## The pool of workers (T-0011, r154; 2026-11-25)

The job system's first half: `parallel { … }` and `parallel for` stop starting a thread per
call or range. All of it is `NATIVE_CPP`'s `parallel_run`; the emitted code is unchanged.

- **The pool.** Started by the first `parallel_run` with more than one job: `core_count() - 1`
  workers through `thread_start`, since the caller runs jobs too. A block's jobs are a
  `JobGroup` on the caller's stack, queued for the workers; the caller runs the first, then
  whatever no worker has taken, then waits. One lock and two condition variables (`SRWLOCK`
  and `CONDITION_VARIABLE` on Windows, pthreads elsewhere; not `<mutex>`, which MinGW's win32
  thread model lacks). It is taken twice a job, and a job is a call or a core's share of a loop.
- **The caller helps with its own group only.** Helping with any queued job would deadlock a
  call that holds a `Mutex` around a nested block, if the job it picked up takes the same lock;
  with per-call threads that job would have waited on another thread. Its own group is safe,
  and enough: every group can finish on its caller alone, so a block inside a pass, every
  worker busy, still ends. If no worker starts, every job runs on the caller, in order, as a
  thread that could not start did before.
- **Exit.** `atexit(pool_stop)`, registered when the pool starts, so after the statics' own
  hook and run before it: the workers are told to stop and joined, so their `#[thread_local]`
  statics are dropped as their threads end, before the memory tracker's report. Without it the
  tracked build of `tests/run/workers` reported 19 leaks, its workers' lists. Only an idle pool
  is stopped: an `exit` while a block runs leaves the workers to the process's end.
- **Measured.** `tests/run/workers`' 2000 loops over 256 elements, debug build, 20 cores: 1.2 s
  with a thread per range, 65–90 ms on the pool. g++ 14 and clang++ 21 compile the runtime
  warning-clean on Windows; the pthread side is left to CI on Linux and macOS.
- **Not done:** jobs a program gives the pool itself, with dependencies, which needs a design;
  a pass's region from its worker's pool (§22.6).
- **Tests.** `tests/run/workers`: a loop every frame, a block inside each pass, loops inside a
  block's calls, and a `#[thread_local]` list on every worker that the tracked build must free.

## `parallel for` (T-0011, D-0120, r153; 2026-11-25)

The parallel loop. §22.3 wrote it `for &mut e in enemies.parallel()`, which r151 had made
impossible: `parallel` is a keyword, so the method could not be named. Asked how to spell it,
the user put the keyword in front of the `for`: `parallel for &mut e in enemies`. So there is
no `.parallel()` and no `query_parallel`; T-0001 (`Arc`) was dropped the same day, since
T-0266's atomic `Rc` covers it.

- **Syntax.** `parallel` followed by `for` is a `for` statement with `ForStmt::parallel` set
  (the keyword's span); a label goes before both. `StmtKind::For { parallel }` in the HIR; the
  formatter and both dumps print it.
- **What splits.** A range or an array or slice is indexed directly. Anything else is the
  iterator `for` would walk, `iter()` or `iter_mut()` for a container, which must implement
  `std`'s new `ParallelIterate` (DZ0432): `passes()` and `part(start, end) -> Self`, from
  `&self` so every part is made at once. `SliceIter` and `SliceIterMut` implement it, which
  covers `List`; `SliceIterMut::part` builds its `&mut` subslice from the slice's pointer under
  `unsafe`. Mono asks for the impl as it does for `Iterate`'s.
- **The body** (`check/parallel_for.rs`). What a pass writes is seen where the checker already
  asks whether a place may be written (`require_mutable`, `require_writable`,
  `require_mutable_receiver`): a place whose root is a local bound before the loop, or a field
  of `self`, is DZ0430. "Before the loop" is a local id below the first the loop made, since
  the HIR builder numbers locals in order. After the body, a walk over the nodes it built finds
  every local from outside it is read through, holding its type to `Share` (DZ0599), and any
  `&mut` reached from one that is passed or bound rather than read through (DZ0430 again: `f(w)`
  for a `w: &mut World`). Each binding is `Send` or `Share` as it is given. A `break`,
  `return` or `continue` that would leave a pass is DZ0431, worked out where the jump finds its
  loop (`LoopFrame::parallel`); a `break` of a loop inside the pass is fine. What needs the main
  thread anywhere in a pass is DZ0598 (`needs_main_thread_as`), a call even inside `unsafe`.
  Where the passes write their elements, a pass that reaches the container they are in other
  than through its element is DZ0433 (`reads_written`): `x += xs[0]` in a loop over `xs`. A
  place is a local and its fields (`field_path`), so `self.scale` beside `self.speeds` is
  apart, and an array's `.len` is allowed. Through a parameter that may be the container
  it is not caught, nor is a block's write through one parameter beside a read through
  another (D-0094 lets both reach a function): T-0268, a design question for the user.
- **Placement and `lends`.** When a binding is `&mut` to something that may own memory, the
  tie walk lends the iterated container to another thread at the loop's subject, so a local
  goes to the heap and a parameter needs `lends` (DZ0425), exactly as for a block's call.
  What a pass makes is on the heap too (`Cx::passes`, `pass_of`), since it runs on a worker.
  The reasons now say "lent to another thread", for the block and the loop alike.
- **C++.** The subject is evaluated once, outside; its passes are counted (`passes`, the
  range's length, or `end() - begin()`); the body becomes a lambda over `lo..hi` capturing by
  reference, with `for`'s bindings inside, so `continue`, labels, drops and `defer` behave as
  in a `for`. `rt::parallel_for` hands it to `native::parallel_range`, which cuts the passes
  into one range per core (`sysconf` or `GetSystemInfo`), in order, and runs them through
  `parallel_run`: a thread per range per loop, until the job system keeps a pool. A pass count
  starts at the range's `lo`. Warning-clean on g++ and clang++.
- **Not yet:** a consuming `parallel for` (refused, deferred to T-0011), a pass's own region
  where it is on the heap, a query keyed by type (§22.8), per-pass output.
- **Tests.** `tests/run/parallel_for` (a list whose elements grow on workers, through a
  function that `lends` it; an array with a pass count; a range with `continue`; a slice with a
  loop that breaks out of itself and a list a pass makes; a method over its own field; an empty
  list); `tests/errors/parallel_for_*.dz` (DZ0430 three ways, DZ0431 three ways, DZ0432,
  DZ0433, DZ0598, DZ0599 twice) and `lends_parallel_for.dz` (DZ0425); `typed` and `typeerrors`;
  `dz_flow`'s `what_a_parallel_for_grows_is_built_on_the_heap`; the parse and format corpora;
  `dz explain` for DZ0430–DZ0433.

## `lends p` (T-0265, D-0119, r152; 2026-11-25)

What replaced r151's runtime lock (below). The user asked what the lock was and whether it
was the best approach; three ways to tell the function that places a container that a block
further down will grow it were put: a clause in the signature, inference across functions,
or the lock. `&mut` alone cannot say it, since nearly every `&mut` is single-threaded. The
user chose the clause, spelled `lends w`.

- **Syntax.** `lends` is a keyword; the clause is a list of names after `kills` and `sends`,
  in any order, parsed as `kills` is (`parse_kills`). `FnDecl::lends`, `FnSig::lends`,
  `dump::lends_str`. A test function named `lends` in `tests/flow/static_kills.dz` was renamed.
- **The checker.** `ties::lendable`: a whole `&mut`, `[]mut` or `^mut` parameter, `&mut self`,
  or a view by value (DZ0427). A function with a `lends` used as a value is DZ0428, since a
  function type has none; an implementation or override lending more than the trait's or the
  base's method is DZ0429 (`lends_within_ceiling`), one diagnostic per clause.
- **What a body lends** (`dz_flow/src/ties/body.rs`). `record_parallel` marks every place a
  block's call writes, and `record_lends` every argument to a callee's `lends` parameter, as
  lent (`BodyAnalysis::lent`), by its root local after the tie walk's references are followed.
  Only what may own memory counts (`may_grow`): the first version asked `both` for `lends c`
  on a `&mut i64`. `report_lends` holds the clause to that, both ways, with the fix `dz fix`
  applies, as `sends` is held (DZ0425, DZ0426).
- **Placement.** For a body with a block or a call to a lending function (`lends_anything`),
  the tie walk is run once more and every lent local leaves (`escape_of_all`): on the heap. It
  follows references, which the direct-use rule of r151 did not: `let r = &mut xs` and
  `parallel { fill(r) … }` left `xs` in the region.
- **Removed**: the guard in every `Allocator` handle method, `ArenaGuard`, `parallel_active`,
  `parallel_depth`, the arena locks, each arena's `m_lock`, `Hir::runs_parallel` and the build
  fact it fed. `std`'s C++ is the same in every program again.

`tests/errors/lends_*.dz` and `lending_function_as_a_value.dz` have one mistake each; `typed/`
has `lends` on a function, a caller passing it on and `&mut self`; `typeerrors/` the checker's
three; a placement test pins what goes to the heap. `tests/run/parallel`'s world lent only to
`frame`, which had been in `main`'s region under the lock, is on the heap.

## `parallel { … }` (T-0011, D-0118, r151; 2026-11-24)

The user asked why a program needs `join!` beside `spawn`: `spawn` takes only values, since
nothing waits for its thread, and `join!` waits, so its calls may borrow. Asked how to build
it, with no closures to carry a call's arguments to a thread, the user chose a block keyword
over a compiler-owned macro, and over `run`, which 43 `.dz` files name. Calls return nothing,
each runs on a thread of its own, and `Rc` is refused, all for now (T-0265 to T-0267).

- **Syntax.** `parallel` is a keyword; `StmtKind::Parallel(Block)` in the AST, so the parser
  takes any statements and the checker says what is wrong with one. Formatted like `while`.
- **The checker** (`dz_check/src/check/parallel.rs`). Each statement must be a call that
  returns nothing (DZ0597). A callee that needs the main thread is caught where
  `needs_main_thread` sees a need at the call's own span (DZ0598), inside `unsafe` too, and
  not charged to the enclosing function. Each argument and receiver is held to `Send`/`Share`
  by how it crosses (DZ0599), with §22.4's help when the type reaches an `Rc` (`holds_rc`).
  The HIR is `StmtKind::Parallel { calls }`.
- **Calls against each other** (`dz_flow/src/ties/body.rs`). The tie walk takes the calls in
  order, as every other pass does; while it walks one, `call_inner` records what its arguments
  reach and whether they write: `&mut`, a `&mut self` receiver, a view by value that is not
  `Share`, and a value moved in (its source kept in `moved_from`, since a `Move` node's places
  are cleared). Pairs that meet on a place, one writing, are DZ0424; `Place::covers` keeps two
  fields, and two elements with known different indices, apart. Since every argument is
  evaluated before any call, a move beside a read is a conflict, not a use after move.
- **Placement.** A local lent `&mut` or given by value to a block's call, and a site made for
  one, go to the heap (`parallel_call`, `lent_shared_to`). A by-value argument read as a copy
  leaves its source where it is; `is_copy` alone said "copy" for `&mut xs` too, since `List`
  can be cloned, and the first version kept such lists in the region.
- **A lock per arena** (§22.6). A container that reaches a block through a parameter was
  placed by a caller that cannot see the block, possibly in its region, and two calls may grow
  two lists of that region at once. Every method of an `Allocator` handle that writes it now
  starts with an `ArenaGuard`, held while `parallel_depth` is above zero. The first version
  took one lock for every allocator but the C heap, which serialised each call's own regions
  too; the user chose a lock per arena instead (`allocator_lock`): a region's or an owner
  arena's own `m_lock` word, none for the heap, and one shared word, recursive, for any other
  allocator. An owner arena takes its parent's lock only while holding its own, and a region
  calls no other allocator, so the order is always child before parent and nothing deadlocks.
  Whether a signature should make the lock unnecessary is T-0265.
- **What the check costs.** Measured against the compiler before it, release, twenty
  alternating runs on this machine: a guard object in each handle method made `frame` 9%
  slower on clang++ (owner arenas, through the vtable); a second copy of the body under the
  check, still 9%; the locked call out of line, `DZ_NOINLINE`, 6.5%; passing it the object's
  address rather than the handle, which then had an address and left a register, 3–4%. On g++
  that version was still 5% on `astar` and 8% on `words`, a load and a branch on every
  allocation. So the check is emitted only for a program with a `parallel` block
  (`Hir::runs_parallel`), which the build folds into its whole-program `templates` fact, so the
  first block added or the last removed emits `std` again; `std`'s compiled copy is keyed by
  its contents. Without a block, every program is within noise of before, `frame` within 1.5%
  (the lock word each arena now carries).
- **C++.** Every argument, receiver and default of each call is bound to a temporary first
  (`hold_args`, taken by `call` for the outer call alone, which forces `emit_args`' binding);
  each call is then a `[&]` lambda, and `::dz::rt::native::parallel_run` runs the first on this
  thread and the others through `thread_start`, joining them, or running a call here when its
  thread did not start. The statement is a C++ block, so the temporaries die after the join.

`tests/run/parallel`, `tests/errors/parallel_*`, `tests/flow/parallel_conflict.dz`, the typed
and typeerrors workspaces, and a placement test cover it. The run test grows a region two calls
share, a call's own region and an owner arena in one block, and gave the same output on fifteen
runs, under `--track-memory` and with regions off. The generated C++ was compiled
warning-clean with g++ and clang++ by hand.

## `Send`, `Share` and `#[main_thread]` (T-0264, r150; 2026-11-24)

What makes `spawn` safe. It was first built as an `unsafe fn`; the user asked that spawning not
be `unsafe` and that the promise of §1.1 hold, so the checks of §22.2 and §22.5 came with it.

- **`Send` and `Share`** (`dz_check/src/threads.rs`). `TypeTable::sendable` and `shareable`
  walk the fields as `copyable` does, with Rust's mapping for references (`&T` is `T` shared,
  `&mut T` moves as `T` and is never shared). `implements` answers both from the walk, so a
  bound `T: Send` needs no new machinery. `std`'s `impl Send` and `impl Share` replace the walk
  for that type and count only in `std` (DZ0596 refuses one elsewhere): the containers, whose
  `^mut Allocator` is placed for the thread, `Mutex` and `Atomic`. A refused bound names the
  field that stops it (`crossing_blocker`).
- **`#[main_thread]`** (`dz_check/src/check.rs`, "the main thread"). A body records what needs
  the main thread outside `unsafe`: a static that is not `#[thread_local]` and whose type does
  not synchronise (`note_static`), every call whose signature is `#[main_thread]` (hooked in
  `check_args`, which every call a program writes passes through), a call through a
  `#[main_thread] fn` value, and making or taking by value a value whose drop is the main
  thread's. `settle_main_thread` holds that to the signature when the body ends: DZ0592 with a
  certain fix that writes the attribute above the declaration at its indentation, DZ0593 with
  one that removes it, and DZ0595 where a trait's method or a base's `virtual` one does not
  allow it. `FnSig` carries `main_thread` and `entry_point`; `Ty::Fn` carries `MainThread`,
  outside its identity as `kills` is, and `assignable` refuses a main-thread function where a
  plain one is wanted (DZ0594).
- **Statics.** "A static whose type is `Share` needs nothing" would let `FRAME_COUNT += 1` race,
  since a `u64` is `Share`. Read instead as a type that synchronises, which `std` says with a
  private trait, `Synchronises`, on `Mutex` and `Atomic`.
- **Drops.** `examples/sdl3`'s `Renderer` frees GPU resources in its `drop`. The user chose that a
  `drop` may be `#[main_thread]`, its type then neither `Send` nor `Share`; making or taking one
  by value needs the main thread too (`TypeTable::dies_on_main_thread`), or a worker could build
  one from its defaults and drop it.
- **C.** A recipe's `thread_safe` (§15.1) is read: `true`, or the functions listed, checked
  against the header as `keeps` is. Everything else imported is `#[main_thread]`, and so is a C
  function pointer. `std`'s `libc` is thread-safe.
- **The type `#[main_thread] fn(…)`** parses, prints and formats.

The migration was `dz fix`: `examples/breakout`, `sokol`, `stb`, `box2d` and `sdl3` (every function
calling raylib, sokol, SDL, OpenGL or ImGui, and `Renderer`'s `drop`), and the run tests that
touch statics. `examples/ownership` and `tests/run/cinterop` say `thread_safe` instead. Three
tests build statics at start-up through constructors that read other statics, from a field's
default, which may run on any thread; they read them inside `unsafe`, vouching for start-up.

`tests/errors/main_thread_*`, `spawn_*`, `send_*` and `attribute_on_a_function_type` have one
mistake each; `typed/` and `typeerrors/` have the rules side by side; `dz_flow`'s placement
tests pin that what a thread is given is built on the heap.

## `spawn` and `Thread` (T-0011, r150; 2026-11-24)

The third of T-0011's pieces. §22.3 decides `spawn!(f(a, b))` and nothing about what it
expands to, so the function underneath is a proposal (D-0117, §22.11): `spawn(entry, value)`
and a `Thread` with `join`. The macro waits, since an expression macro cannot declare the
struct a call's arguments need.

- **`std`** (`std/sync/thread.dz`). `spawn<A>` builds a `Start<A>` of the function and the
  value in a `Global` allocation, and starts the generic `start_thread<A>`, passed as a plain
  `fn(^mut u8)` value, on it. The thread moves the value out and frees the block before it calls
  `entry`, so a thread that never returns holds nothing. A `Thread` is one word, zero once
  joined, and its drop detaches it if it was not.
- **The runtime** (`NATIVE_CPP`). `_beginthreadex` and `WaitForSingleObject` on Windows,
  `pthread_create` elsewhere, with a malloc'd record for the `pthread_t`, since it may be zero or
  a pointer. Not `std::thread`: `<thread>` is missing from MinGW's win32 thread model. The link
  line gains `-pthread` off Windows (`toolchain::link`), for glibc before 2.34.
- **Safe**, with T-0264's checks, above.

`tests/run/threads` joins one thread, eight racing on an atomic and eight on a mutex, a struct
carrying two values, a handle dropped unjoined, and a value with a destructor that runs once,
on the thread. Clean under `--track-memory`.

## Constructor visibility (D-0115, r148; 2026-11-23)

Found while building `Mutex<T>`: its guard's `pub(module)` constructor could be called from
any module, because the constructor call never checked visibility. The user chose private by
default, as for every other member (§4).

- **The checker.** A constructor call and a `: Base(…)` initialiser both go through
  `check_member_visible`, so the error is the existing `DZ0506`, naming the constructor.
- **The migration.** Every constructor with no keyword became `pub`, so no program lost access:
  128 in `std`, `examples` and the test corpora, the programs embedded in Rust tests and
  `dz explain`, the spec's examples, and the project `tools/bench_scale.py` generates. The
  lexer, parser, formatter and expansion corpora are untouched, since they do not check types.

`tests/errors/constructor_*` cover a private, a `protected` and a `pub(module)` constructor
reached from outside, and a private base. A two-module matrix, run by hand, covered overloads,
generics, factories, trait implementations and field defaults.

That matrix also found that default initialisation built a value with no call at all. The user
chose C++'s and Rust's answer (T-0262): `missing_default` decides whether a type can be built at
its default from a given place, and a `let`, a constructor's fields and each generic instance
ask it, all as `DZ0590`. `tests/errors/default_*` and `constructor_leaves_*` pin it.

It left one bug visible, T-0263: the emitted C++ default-initialised every field before a
constructor's or a move's body, so a field's zero-argument constructor ran when it should not.
That was fixed on its own (r149, D-0116; `docs/log/tooling.md`).

## `Mutex<T>` (T-0011, r147; 2026-11-23)

The second of T-0011's pieces. D-0096 gave it no API, so the shape is a proposal (D-0114,
§22.10): `lock()` returns a view struct, `MutexGuard<T>`, that unlocks when dropped.

- **`std`** (`std/sync/mutex.dz`, `mutex_guard.dz`). `get` and `get_mut` are `in self@held`, a
  tie on the guard's own `bool`. A tie on its `&Mutex` field would name what the view views, and
  so let a reference outlive the guard (§6.7). The result really points into the mutex, so a
  pointer cast under `unsafe` vouches for the shorter tie. The same `bool` makes a moved-from guard
  safe: a move resets the source to its defaults and still runs its drop (§6.4), which on the
  first version unlocked through a null reference.
- **The runtime** (`NATIVE_CPP`). One word, zero when unlocked, so a `Mutex` needs no OS setup
  or teardown and can start in a static: a three-state futex on Linux, `SRWLOCK` on Windows,
  `os_unfair_lock` on macOS, and a yielding spin lock elsewhere.
- **The checker.** `is_static_initialiser` accepts `Mutex<T>(v)`, for a `v` a static may start
  as.

`tests/run/mutex` has eight native threads on a counter, a two-field invariant and a growing
`List`. `tests/errors/mutex_*` pin the ways a reference could outlive the lock. Checked by hand
on g++ and clang++: warning-clean at `-O2`, five clean runs under ThreadSanitizer, and 60
contended runs with no hang.

## `Atomic<T>` (T-0011, r146; 2026-11-23)

The first of T-0011's four pieces. The user chose one generic type and sequentially
consistent operations only (D-0113, §22.9).

- **`std`** (`std/sync/atomic.dz`). The bounds, `AtomicValue` and `AtomicInteger`, are private
  traits, so a program can neither name nor implement them. `add` and `sub` come from an
  `impl` bounded on `AtomicInteger`, so `Atomic<bool>` has neither. `impl Clone` is what makes
  the type not plain data.
- **The runtime** (`NATIVE_CPP`). Six functions take their operands by address and a width,
  so one set serves every `T`. C++17 has no `atomic_ref`, so GCC and Clang use the `__atomic`
  builtins and `cl.exe` casts to `std::atomic<T>`, with assertions that it has `T`'s layout.
  They live in `dz_native.cpp`, so each operation is a real call for now; moving them into the
  header is the obvious step if a benchmark shows it.
- **The checker.** `is_static_initialiser` accepts `Atomic<T>(constant)`. C++ emission needed
  nothing: such a static is a `BuiltStatic`, built from `main` before any thread starts.

`tests/run/atomics` races eight native threads on every operation and checks each width's
wrapping. Checked by hand on g++ and clang++: warning-clean at `-O2` and five clean runs under
ThreadSanitizer (the CI job is T-0248). `Send` and `Share` are not built, so nothing yet
refuses a plain value shared between threads.

## Checked type-keyed storage (T-0246)

`TypeMap` holds one owned value per type. Each entry is boxed behind a private
abstract base, whose virtual method supplies the stored type's `TypeId`. Lookups
check that identity before downcasting. A build with `type_info = "none"` leaves
the map out of `std`.

Its API is `len`, `get<T>`, `get_mut<T>` and `insert<T>`, and nothing more. The first
version also handed out insertion slots, with `get_mut_at` and a callback-taking
`update_at`, which existed for the ECS's despawn alone; they were taken out the same
day. The ECS now keeps one remover per component type, a generic function pushed
with the storage, that finds its storage by type, so nothing ties the remover list's
order to the map's. Despawn is the one path that pays a lookup per storage.

What the remover kills needs one indirection. A kill through `T`'s storage would be
`self@stored@items`, a tie the map's private entry type does not have, so the remover
takes the entity out through a function value declared `kills storage`, which the
checker reads as all of `self@stored`. A tie per type (§22.8) makes it direct.
The remover is a free function because a method named as a value checks clean and
then fails in C++ generation, DZ0804 (T-0261).

`tests/run/type_map` checks missing and mismatched lookups, values kept while the
map grows, and replacement dropping the old value without adding an entry.
`tests/errors/type_map_values.dz` checks that replacement ends a prior borrow.

## Synchronized memory tracking (T-0038)

One native lock covers records, frees, table growth, trusted element checks, and
the final leak report (§14.2). A free can find its record even when a different
thread made the allocation. Untracked builds bypass the lock. A separate exit
static closes and reports the table under the lock, so teardown never moves the
shared table out of its static storage.

The `thread_statics` fixture now has four workers allocate concurrently, grow the
table, and free one another's blocks. The previous tracker panicked on a valid free.

## Thread-local drops on workers (T-0247)

The first use of a thread-local static that needs initialization or a drop installs
a worker exit hook and initializes that thread's managed statics in dependency and
declaration order. The generated hook walks the same order backwards at thread exit.
It drops only thread-local values and resets each to its default before running its
drop, so later drops can still read it. The primary thread's process exit hook keeps
the existing order for both kinds of static (spec §7.7, §22.5).

The cells use trivially destructible storage so C++ does not end their lifetimes
before the generated hooks run. MinGW's POSIX thread model uses a pthread cleanup
callback because its C++ TLS destructors can run after the emulated TLS is freed.
The `thread_statics` run fixture checks the drop order across two modules, on two
native workers and the main thread, including a worker allocation that must be
released before the main thread's memory tracker reports.

## `mut` parameters (r145; 2026-11-18)

What deep `&` cost (below): an iterator taken by value could not step itself, since a
parameter was never writable. The user chose Rust's answer, `mut it: T`.

- **Parser** (`parse_params` in `dz_parse/src/item.rs`): an optional `mut` before a
  parameter's name, kept as `Param::is_mut`. `mut self` is read and refused with the message
  `self` by value always had. The AST dump and the formatter print it.
- **Checker** (the parameter loop of `function` in `dz_check/src/check.rs`): the parameter
  binds writable when `mut`; on a reference (`Ty::Ref`) it is `DZ0591`, new, since assigning
  to a reference writes through it with or without `mut`. A `&str`, a slice, a raw pointer
  and a view struct by value are re-pointed or changed in place, so they take `mut`.
- **The help for writing a parameter that is not `mut`** now points at the signature
  (`param_write_help`), for a parameter taken by value only: a reference is made writable by
  `&mut` in its type and `self` by `&mut self`, so neither is told to add `mut`.
- **C++**: nothing new. An owning by-value parameter was already moved into a local at the
  top of the body (M5), and a plain one is a C++ value parameter, which C++ lets the body
  write. Checked on clang++ and g++ with an iterator, an `i32`, a `&str` and a `String`.

Tests: `tests/errors/mut_on_a_reference_parameter.dz`; `typeerrors` gains a by-value
iterator stepped without `mut` (`DZ0507`) and `mut` on a `&mut i32` (`DZ0591`), `typed` the
four kinds accepted; the parse and fmt corpora a `mut` parameter, the fmt one written with
two spaces, which the formatter makes one; `dz explain DZ0591`. `tests/flow/clean.dz`'s
`taken` loses its `let mut walk = it`.

## Deep `&`, and `Iterate::get` takes `&mut self` (T-0258, r144; 2026-11-18)

The first piece of M19 that is code. Trying to break D-0096 (T-0245) found that `&` was
shallow, as C++'s `const` is: through `&self` a view struct's `&mut` field could be written,
so `fn reader(h: &Holder) { h.bump() }` wrote, and two threads given one `&` could race. The
user decided `&` is deep: nothing reachable through a `&` is written (spec §5.2).

**The checker.** Two places give a view's writable reference its read-only type, `&mut T` as
`&T` and `[]mut T` as `[]T` (`read_only_view` in `dz_check/src/check.rs`):

- a method taking `&self` binds its struct's fields unqualified (`bind_self_field`), and now
  binds such a field at the read-only type;
- a field access `base.f` whose base is reached through a `&` (`reached_through_shared`: a
  `&` or `[]` in the base's own type, or a value held by a `&self` field, followed down
  through fields and indexes) gets the read-only type.

Everything else follows from the types: assignment (`place_mutability`), a `&mut self`
method's receiver (`require_mutable_receiver`), `&mut` of a place, and passing the field on
as `&mut` all read the expression's type. A raw `^mut` field is left alone, since writing
through any raw pointer already needs `unsafe`, which vouches for it. The error is the
existing `DZ0507`, with a help that names the field and the rule
(`read_only_view_help`); the expressions that were downgraded are remembered by span
(`read_only_views`) and the downgraded fields by name (`read_only_fields`) only for that help.

**`Iterate::get` takes `&mut self`**, as Rust's `next` does, so an iterator may still hand
out `&mut` items. Every implementation changes, since a receiver must match its trait's
(`DZ0533`): the trait and 16 in `std`, the two `ecs` queries (`tests/bench_programs/ecs` and
`examples/ecs`) and 17 in the test corpora. A `for` loop calls `get` on its own local, so no
loop changed.

**What it costs a program.** Code that stepped an iterator through a `&` now takes it as
`&mut`, and since Dazzle cannot take `&mut` of a temporary, binds it first:
`first(&xs.iter())` became `let mut it = xs.iter(); first(&mut it)` in the spec's examples
(§6.7, §8.5), `dz explain DZ0560`, the feature matrix and four corpus programs. **An
iterator taken by value as a parameter cannot step itself**, since a parameter is not
writable and Dazzle has no `mut` parameters: `fn taken<view T: Iterate>(it: T)` moves it
into a `let mut walk = it` first; r145 answers it with `mut` parameters (above).

**Tests.** `tests/workspace/typeerrors` has the three mistakes (writing through the field in
a `&self` method, calling a `&mut self` method on it, writing through it from a `&` parameter),
each `DZ0507`; `tests/workspace/typed` has the same through `&mut self` and `&mut`, accepted,
and a read through `&self`. `hir_typed` shows the change where it applies: `std`'s
iterators' `valid(&self)` read their `&mut` fields as `&`.

## `Once<T>` and channels (T-0296, r209; 2026-12-06)

D-0096 promised both and gave them no API; the user took the proposed ones (D-0152).
`Once<T>(build)` builds its value on first use rather than being set, so a static of one is
never missing a value, and a reader that finds it built takes no lock: an `Atomic<bool>` says
so, and the `Mutex` lock word serialises the build. The value is on the heap, reached through
a raw pointer in a small struct written through `&self` as `Mutex::value` is.

The channel is many senders and one receiver, unbounded. `spawn` takes no `Rc`, so the ends
share a heap block of their own, counted under the queue's lock: the last end to go drops
what was never received and frees it. Every notify is made with the lock held, so a receiver
that frees the block after a sender's last look cannot be notified after it is gone.

Waiting needed a primitive the runtime lacked, a signal beside the lock. On Windows it is a
`CONDITION_VARIABLE` with the SRW lock that is already a `Mutex`'s state; on Linux a futex on
a count, which the waiter reads under the lock, so a notify between its unlock and its sleep
changes the count and the sleep returns at once. Both are a zeroed word, so a channel needs no
setup.

Two things followed from writing them. A `static` may start as a function's name (`FnItem` in
`is_static_initialiser`), which a `Once` needs and C has always allowed. And `recv` takes
`&self`, since `let (tx, mut rx)` is not Dazzle: `mut` goes on the whole `let`. A test that
held its own sender in `let _mine = tx` waited forever, as it should: the binding keeps the
sender alive to the end of the scope.

## A pass count over an iterator that skips (T-0297, r210; 2026-12-06)

The user took the spec change over a second trait: a query keeps `indexed()` in a
`parallel for`, and its counts have gaps. The compiler was already doing that, so the change
is the spec, `ParallelIterate`'s doc, and a case in `tests/run/parallel_for` that writes
each pass's count into its element and checks the counts are distinct and below `passes()`,
the two things that do not depend on how many cores the machine has.

## What a `parallel` block hands back (T-0267, r211; 2026-12-06)

The user chose a `let` per line over a tuple-valued block (D-0153), since positions let a
call added later or a `bool` read from the wrong place go unnoticed, and allowed `or return`,
the first failure in written order. The `or` clauses run after the block, on its thread,
rather than on the workers: in written order, and held to nothing of §22.2.

The block keeps one HIR statement; a `let` line's call writes into a hidden local the
statement declares, and the checker places an ordinary `let` after the block that reads it.
Every later phase then sees the `let` it always saw, moves and placement included, and only
the ties walk learned to bind the hidden local from its call, which ties a returned view. The
resolver binds the names after the block, and a line naming an earlier line's result is
DZ0324. Two details came out of running it. A clause's own block took the pending `let`s
into itself, so they are handed over only when all are made. And the hidden local, dropped as
a moved-from value at the end of its scope, ran a program's own `drop` on nothing, so its
drop leaves the scope once its `let` has moved it out.

ThreadSanitizer, on the test's `or return` case, found two workers making errors at once
into the runtime's one ring of four messages; it is each thread's own now. T-0435 records a
region skipping a `drop` that prints, met writing the test.

## The ECS battle across cores (T-0295; 2026-12-06)

The user chose an opt-in mode over changing the benchmark: `battle <units> <steps> parallel`
runs `separate` and `fight` as `parallel for` loops whose passes write only their own unit's
slot of a list made before the loop, and a serial loop puts the slots back. A unit's slot
adds its pushes in the order the serial pair walk would have, so the checksum is the serial
run's on both compilers, and the C++ and Rust halves did not change. With no third argument
the program is still the one compared with them. 8000 units and 20 steps go from 3.9 s to
0.35 s with clang and from 3.4 s to 0.37 s with gcc, on 16 cores; `movement`, linear, stays
serial. The test suite runs the battle again with `parallel_args.txt` and requires the same
checksum.

## `Rc` counts atomic per type (T-0278, r212; 2026-12-06)

The user asked for a measurement first. With one `parallel for` over a list of `i32` in a
program, cloning 20000 `Rc<Texture>`s into a batch, 200 times, took 20.6 ms with the
whole-program atomic counts and 4.4 ms with plain ones; reads through `if let` barely moved,
since T-0002 takes no count there. So the counts are atomic per type now (D-0154): `std`'s
`Rc<T>` and `Weak<T>` ask `counted_across_threads(T)`, a builtin only `std` may call, which
each instance answers from `SharedCounts`, the `Rc` types any `parallel` block or `parallel
for` reaches.

The set is worked out from the bodies as written, not from monomorphization's instances,
because `dz build` fingerprints it before deciding what to rebuild, and instances come after
that. A generic body whose parallel code reaches a type parameter makes every count atomic.
The walk follows an `Rc`'s value as well as its fields, which the checks of §22.4 do not
need but the counts do: a pass reaching an `Rc<Scene>` may clone the `Rc<Mesh>` it holds.
The plain counts moved from the C runtime into `std` itself, so the C compiler sees them;
`DZ_PARALLEL` is gone. The incremental test's first `parallel` block reached no `Rc`, so it
no longer turned anything atomic; it reads through one now.

## The ECS benchmark on one query over a pack (T-0301; 2026-12-06)

The bench library's `query<A>` and `query2<A, B>` became one `world.query<&Position, &mut
Velocity>()`, as `examples/ecs` has, and the world a tie per component type, so
`tests/run/ecs_side_by_side` can run two systems of the battle's library side by side in a
`parallel` block, the half of M19's criterion that was left. It is clean under
ThreadSanitizer with clang and gcc, and a block where one system writes what the other reads
is DZ0424.

The task said to measure it against `query2` before keeping it. At first it took 7.8x as
long with clang: each storage answered the entity at a row as an `Entity?`, and the
optional, 12 bytes with the value at offset 4, was written a field at a time and read back
whole, a store-forwarding stall every row (IPC 1.35 against 5.8). A sentinel entity took
it to 1.7x; finding the walked storage once, when the query starts, and not probing it, to
1.35x (clang 119 against 163 ms, gcc 106 against 140, same checksums). What is left is the
query's state on the stack and a flag tested per row, neither unswitched by the C
compilers. The user kept the general query and left the rest to codegen: T-0436 for the
query, T-0437 for the optional's layout. T-0436 won it back the same day
(`docs/log/tooling.md`).

## A `parallel for` over a range spanning its type (T-0402; 2026-12-06)

A `parallel for` over a range counted its passes as `(size_t)(end - start)`, the
subtraction in the element's type, which overflows a signed one when the range spans more
than half of it: undefined in C. The ends are now subtracted as `uint64_t`, which is exact
for every integer width once `end > start` is known. An inclusive range over every value of
a 64-bit type is one pass more than a `size_t` counts; `dz_passes_inclusive` in the
runtime refuses it with a panic before any pass runs, since no machine would finish it. The
same holds for a `Range` value's count.

The fixture, `tests/run/hazards_panic_parallel_range`, met a second bug on its way: a pass
binding `_` emitted its item as a statement, `(int32_t)(t_1 + dz_k);`, which clang and gcc
warn has no effect (invariant 7). An unused item is cast to `void` now. An `i32` range
spanning its type is four billion passes, too slow for a test, so the fixture spans `i64`,
which the old count overflowed the same way.

## A type's part named by its type (T-0285; 2026-12-06)

DZ0424, and DZ0413 to DZ0415, spelled a place in one type's part as the private field holding
it, `w.m_sets.m_entries[*]`, or as a tie naming every part, `w@sets`, so a conflict between
two systems did not say which component. They name it now: `w@[List<Position>]`.

A part's step holds a hash of its type, which is `Copy` and compared often, so the type is
kept beside it rather than in it: each thread remembers the type behind each hash it made, and
the report reads it back. The report matches the type's keyed tie, `tie @[T] =
m_entries[T]@value`, against the place in two forms: a place that names the part, which a
path may go on into (`m@[Position].x`), and one that ends in it, below the container keeping
it, which is what a query's conflict is found as. A suggested clause names the part the same
way.

## A keyed clause through a function value (T-0284; 2026-12-06)

`let f = grow<i32>`, with `grow<T>` saying `kills s@[List<T>]@items`, then `f(&mut s, 1)`, was
DZ0436: a function value kept its clauses as written, and a call through it read them with no
type for the keyed step to name. A function type's clauses now carry the type each keyed step
names, by the step's span, as a signature's `tie_keys` do: substituted for the type arguments
a function was named with, lowered where a function type is written, and handed to the call
through `fn_type_sig`.

Storing such a function in a written type was refused too, with DZ0568: two clauses were
compared step by step as text, and a keyed step never matched another. It is compared by the
type it names now, so `@[List<T>]` read for `T = i32` is the type's `@[List<i32>]`, and
another type's part is still refused.

Writing the fixture met another limitation, T-0439: two pushes in a row through one view of a
type's part are refused.

## An array given as a slice to a function returning a view of it (T-0298; 2026-12-06)

`let mut found = evens(&mut xs)`, with `xs` an array and `evens(slice: &mut []i32) -> Evens in
slice`, was DZ0436, "aggregate view bindings are not modeled yet", where binding `xs[..]`
first was accepted. The checker hands the call the array itself, typed as the array, and the
ties check binds a slice parameter by what its argument views: an array views nothing, so the
result was in nothing, and a view struct in nothing is what the binding cannot follow. An
array argument for a slice parameter is now the place the slice views. A view of a local
array returned through it is refused, DZ0413, as one of a local slice is.

## Fallible function types (T-0344, T-0431; 2026-12-06)

`fn(text: &str) !-> i32` is a type: the parser had eaten `!->` as `->`, and a fallible
function or method named as a value got a type that could not fail, so `f(8) or 0` was
DZ0525 and nothing reached its error. A call through a `!->` value is now a fallible call.
The user settled which way functions convert: one that cannot fail fits a type that may, and
not the other way, so a type need not be fallible to be safe and a fallible one is for the
places that must take functions that fail.

**The type.** `TypeKind::Fn` carries `fallible`. In the checker a fallible function type is a
`Ty::Fn` whose `ret` is `Ty::Fallible(T)`, which is what a closure's type already was and what
a call's type is, so the call needed no new path. `Checker::value_ret` gives a function named
as a value the fallible type when the type wanted is one, and `fn_value_type_args` reads a
generic function's arguments off it.

**C.** A fallible C function returns `res_T`; a plain function value is a bare pointer, so it
cannot become a `res_T` one at run time. Only a function named where a `!->` type is wanted
converts, through a generated stand-in, `<fn>__as_fallible`, that returns its value as a
success (`fallible_value`). A value already of a plain type is DZ0501, its help saying to name
the function. `return f(x)` through a `!->` value in a fallible function assigned the result
struct to the value in C; `Lower::return_passed` now returns its value or its error.

**Tests.** `tests/run/fallible_fn_values`; `tests/errors/fallible_fn_as_plain_fn.dz`,
`plain_fn_value_as_fallible.dz`, `fallible_fn_value_unhandled.dz`; a case each in `typed/` and
`typeerrors/`; the parser's and formatter's corpora keep `!->`.

## A consuming `parallel for` (T-0011, r215; 2026-12-06)

`parallel for e in crates` over an array the function owns, of elements that are not plain, was
refused as not supported yet. Nothing in it needed a design: the checker already makes a loop
that binds by value over such an array consuming (D-0106), and already holds a by-value
element to `Send` (DZ0599), which a type whose drop is `#[main_thread]` is not. The lowering
gives each pass its element to own, so the pass drops it on its own thread. The array was
moved out of its place before the loop, and that place, left empty, is what is dropped after
it; no pass can stop early (DZ0431), so every element is taken, and the slots need no reset.

`tests/run/parallel_for` drops sixteen crates, one at a pass's end, one at a `continue`, one
in a call it is handed to, and adds their ids as they drop: 136 is each once. A moved-from
value's drop still runs on its reset (§6.4), which a drop that counts every call sees, so the
count is of ids, which a reset sets to 0. The help a `Send` refusal gives for the type itself now reads "since it is a
`Window`, whose drop runs on the main thread only".

## A callback a library is given may run on any thread (T-0366, r226; 2026-12-07)

D-0151's option 2, named per callback. `foreign_ty` makes a C function pointer
`(fn(…))?` with `MainThread(false)`, so the existing `DZ0594` refuses a `#[main_thread]`
function given for it; the check now looks through the optional, and its help names the
recipe key when the type is one. The key is `same_thread`, beside `keeps` and `thread_safe`:
`dz_project` reads it into `Trust::same_thread`, and `unknown_callbacks` checks each entry,
a function as `keeps` names one (through `unknown_names`) or `Type.field` naming a field
whose type is a function pointer. `same_thread_fn` in `dz_check` turns a listed function's
callback parameters, free function or method, and a listed field into a
`#[main_thread] fn`. `loader_fn` does the same for a function pointer in a global or a
macro, glad's form, which Dazzle calls and never hands over, so OpenGL calls stay on the
main thread as before. Examples given the line: `sokol` and `box2d` (sokol_app's four
callbacks and the three loggers' `func`, whose `slog_func` is sokol's and so
`#[main_thread]`), `sdl3` (`gladLoadGL`, handed `SDL_GL_GetProcAddress`); `miniaudio`'s
`fill` and `jolt` already fit. `tests/run/cpphazards` names `hz::call_twice`, which its
`reenter` is given. Tests: four cases in `c_interop_hazards_are_refused` (a parameter and a
field refused, both accepted when named, a plain function anywhere),
`a_recipe_same_thread_names_what_the_header_declares`, and `same thread` in
`tests/run/cinterop`, a `#[main_thread]` function that calls `mini` given to `mini_apply`.

## The documents say the promise holds across threads (2026-12-07)

§0.1, §1.1, §6.7, §22, the spec's index and the README still read as if Dazzle were safe on
one thread only: "threads, until §22 is built (T-0011)", "single-threaded until §18.11 is
decided", "partly built", "applies to single-threaded safe Dazzle code". T-0011 closed with
0.3, and 0.4 added closures, `Once` and channels, so they now say what is built: a program with
no `unsafe` has no undefined behaviour on one thread or many, data races included. §1.1's list
of where the promise ends gains `std`'s hand-written `Send` and `Share` and a recipe's word
that C is thread-safe, and says of running out of stack what is still true: only a frame
larger than the guard page, built by TCC or Apple's clang, can miss the guard. The website's
pages were changed the same way. No rule changed, so no revision row.

Checking §22.7 against the compiler found a hole, T-0470: a closure's captures are not
checked where it runs at the same time, so two closures that each write a captured local run
side by side, and race.

## A closure's captures checked where it runs at the same time (T-0470; 2026-12-10)

§22.7 said a closure handed to code that runs at once has its captures checked as arguments
are; neither check looked. `run(fn() { n += 1 })` twice in a `parallel` block, or once in a
`parallel for`, checked clean and raced (29301 for 100003). The flow now gives a `parallel`
call each capture of a closure argument as an argument of its own, following a local bound
once to a closure; the checker reports a closure made in a pass that writes a place from
outside the loop, and a pass using an outer closure that writes or may. Values whose type is
or holds a `view fn` and whose closure is not known, a parameter or a view struct's field,
are taken to write everything they view (spec r236). Found on the way: a loop's "from
outside" test compared a closure body's locals with the loop's body's numbering, so
`let mut k = 0; k += 1` in a closure made in a pass was refused, DZ0430 on `k`; the loop now
records how many closures it is inside.


## Whether a call writes an `Rc`'s value, worked out from the bodies (T-0544; 2026-12-10)

Probing nested `parallel` code found that a function lent an `Rc` through `&` was taken to
read its value only, though it can clone the handle and write through the clone, or write
through one kept in a `#[thread_local]`. With no `unsafe`, programs raced (1,953,647 for
2,000,000; 841,136 for 1,600,000 in a `parallel for`), corrupted the heap pushing to one list
from four calls, and, on one thread, read freed text after a call renamed it through a clone:
T-0527's fix assumed the same thing. The user chose the whole-program answer over a clause
(D-0162, r253).

`dz_flow/src/rc_writes.rs` works out, for every function and closure outside `std`, which
`Rc<T>` values it may write: a `Guarded` node on an `Rc` whose target is writable, unless an
`if let` binds it as a copy or `&` or an `or` reads it so; then, to a fixpoint, what it calls
(a method with its overrides, a trait's method or one not found as every method of the name),
what it drops (types whose `drop` writes, found through fields and type arguments), and the
function values it is given. A call through a function's own parameter is its caller's to
count, where the value is given; any other call through a value, a list of systems' say,
counts every function and closure made into a value of a type that fits it (the same
parameters, a result that converts; clauses left out, which only widen what fits), so a list
of readers is not refused for a writer of another type. Stored functions that change atomics,
in an `Rc` or a static, are accepted and count exactly (3,600,000 of 3,600,000). The ties walk reads the summary at each call: T-0527's
`rc_values_written` kills the shared value, `record_parallel` adds a write of the shared
place at the call, and a call or a writable guard inside a pass is DZ0430. The summary's
fingerprint goes into the body cache's key, since a body's findings now depend on others'
bodies. A conflict prefers a pair that both write, so two such calls are said as two writes.
`tests/flow/rc_written_unseen.dz` holds every program found, refused, beside reads that stay
side by side.


## A `parallel` call through a function value (T-0546; 2026-12-11)

A `parallel` block whose call went through a function value, a system of a list of them
(§22.12), checked clean and then stopped `dz build` with a DZ0801 that named no line. The
lowering made jobs only for calls by name. `parallel_value_job` now evaluates the value first,
as a call's callee is, and stores it in the job beside the arguments; the job's thunk calls
through it, a `view fn` with its captures as `call_view_fn` does, and writes a result to the
`let` after the block through the same `parallel_result` as a named call.

Every DZ0801 had no label, so a gap in the backend named no place in the program. The
lowering now keeps the span of the expression it is in, and a gap points at it. That is the
closest expression, not always the one at fault: it is the best the backend can do without
threading a span into every `unsupported`.


## A `parallel` block's `let` in a loop (T-0545; 2026-12-11)

A block that bound a result, in a loop, was refused on the second pass as DZ0401, naming the
checker's hidden local `result·`. The checker binds each call's result to that local and the
`let` after the block moves it out; the move pass saw the move but not the block writing the
local again. Its `Parallel` arm now revives every result local after the calls, as a `let`
does. A diagnostic that would name a local whose name ends in `·` says "what this call
returns" instead (invariant 5), though nothing reaches it now.


## Two `Rc`s made apart are written apart (T-0543; 2026-12-11)

Two `Rc<Counter>`s, each made by its own `Rc<Counter>(…)` and never copied, were refused
side by side in a `parallel` block: every `Rc<T>`'s value was one place (D-0094 point 2).
The user ruled out a two-handle guard and a `Mutex` inside `Rc`, asked whether the language
could track the handles, and chose the whole program (D-0164, r255).

`dz_flow/src/births.rs` numbers every `Rc<T>(…)` of the program and follows, flow-
insensitively, which birthplaces each handle may come from: through handle locals (a
reference local stands for what it points at), fields declared as handles, keyed by the
declaring struct, and the parameters and results of bodies only called by name. Anything else
goes to a pool that always holds `UNKNOWN`, and a cell written out of sight takes the pool in.
`RcWrites` carries the result, so every walk given the whole program has it, and each type a
function writes now carries its birthplaces. In the ties walk a guard's value is
`root.Storage.Element(b)` per birthplace, apart as two literal indices are, and two accesses
through `Rc`s meet only when their birthplaces do.

Compile time, measured before settling: the roguelike's `dz check` 188.0 ms to 188.7 ms,
everything real within 1.5%. A generated all-`Rc` program first took 8 and 45 times as long
at 12,600 and 37,800 lines: a writing call killed one place per birthplace it may write,
thousands through a `&mut World`. It now kills only the birthplaces the body's guards hold,
and what a struct reaches is worked out once per struct; the cost is 16% at both sizes. The
whole suite passed with no result changed.

## Handles lent as `&mut` are read unless a body writes them (T-0558, D-0165, r257; 2026-12-11)

T-0266's two type-only rules for handles in parallel code are gone. `record_parallel` takes
every handle an argument or receiver reaches as read; what a call writes through any handle is
`call_writes`'s, from the bodies over the whole program (T-0544). The checker's
`elements_share_handles` (DZ0599 for an element holding a handle) is removed: a pass that writes
through one is DZ0430, said by `dz_flow` at the write. Replacing a handle writes its holder's
place, which the rule between calls already sees, and dropping one lowers an atomic count, so
neither is a write of the value. The roguelike met it: with an `Rc<Breed>` in every `Actor`,
two games played side by side were refused though nothing writes a `Breed`.
`tests/run/parallel_rc` swaps handles sharing one value from two calls and from every pass, and
its counts come back exact under ThreadSanitizer. The one-thread rule, a call given `&mut` ends
views into every value of the type, is unchanged.

## Only the part a lending call may grow is lent (T-0529; 2026-12-14)

A struct lent to another thread was built in the shared region whole: in `fn frame(w: &mut
World) kills w.names@items lends w`, `main`'s `World{ units: List<Unit>(), names:
List<String>() }` put both lists there, though only `names` may grow on the other thread.
Spec §22.12 lends only what the function may grow, which its `kills` clause says. The ties
walk now records the place under the local, `BodyAnalysis::lent_places`: for a lending call,
each kill of the lent root, below the argument's own fields; for a `parallel` call, what an
argument reaches where its callee's `kills` names that parameter, or names `self` for the
receiver. Placement follows a site into its `let` through the struct literals that hold it
(`fields_within`), so it knows the site is under `w.units`, and only a lent place that meets
that path sends it on. A `parallel` call in the body takes the same answer
(`not_grown_by`) wherever the walk followed the whole body. A local the walk lent with no
place, or a body it gave up on, is lent whole, as before.

The `parallel` rule is new. It used to count every `&mut` or view argument of a type that
could own memory as grown. By §6.7 a function with no clause kills nothing, and growing kills
`@items`, so `scale(&mut left, 2)` writing `x *= by` grows nothing. Seven sites of the corpus
left the shared region for `main`'s: `examples/ecs`'s world, `ecs_side_by_side`'s,
`pack_query`'s, `shared_reads`'s, one of `parallel_rc`'s lists and both of `workers`'s.
Each is written in place on another thread and never grown there.
`tests/run/lent_part` is the task's program and runs under ThreadSanitizer with the rest.
An assignment into a field, `w.units = List()`, still lends the whole local.

## A struct that holds an `Rc` of itself no longer overflows the checker (T-0652; 2026-12-14)

`dz check` died with a stack overflow, and no diagnostic, on a `Node` holding an `Rc<Node>`
lent as `&mut` to a recursive call; a `List<Rc<Node>>` and a tree with a `Weak` parent did the
same. It came in with T-0543, so 0.4.1 has it. `Births::reached_by_type` worked out what a
struct with no type arguments reaches in a walk of its own, with a new `seen`, and cached it
only once the walk returned, so `Node`, met again through `Rc<Node>`'s type argument, started
another walk, without end.

Passing the outer `seen` on would end it, but then the cache would keep an answer cut short
where the walk met a struct it was already in, which leaves out that struct's fields: a
birthplace missing from what an argument reaches is a write let through. So a struct whose
answer is being worked out is now marked (`Births::walking`). Met again inside its own walk,
its fields are walked there, in that walk's `seen`, rather than started afresh; any other
struct still gets a walk of its own, so what is cached is always all a struct reaches.
`tests/flow/rc_birthplaces_cycle.dz` holds the three shapes, which now check, and the cycle
that must keep its birthplace: `Right { left: Rc<Left>, sibling: Rc<Right> }` asked about
before `Left { right: Rc<Right> }`, and a `Left` whose `right.sibling` is the `Right` lent
beside it is refused (DZ0424), which passing `seen` on and caching accepted. A `Left` beside a
`Right` made elsewhere is still accepted.

The task's loop `for &mut item in &mut m.items { each(&mut item) }` now checks too, and is
refused with DZ0413: the recursive call may grow the list it loops over, through an `item`
that may be `m` itself. The indexed loop is accepted.

- **A call inside `unsafe` still needs the main thread** (T-0707). `unsafe` vouches for a
  static, never for where a function runs (spec §22.5), but the function's own check
  dropped a call's need inside it, where the `parallel for` check held it. raylib's binding
  0.3.1 freed with `MemFree` that way; 0.3.2 marks raylib's allocators `thread_safe`.

## Statics at exit, beside running threads (T-0799, r326; 2026-12-22)

D-0186 asks two things at exit: is this the main thread, and has every other ended. The second
answers the first, since a thread calling `exit` has not ended, so there is one count and nothing that
says which thread is which.

The count goes down after a thread's thread-local drops, or a drop that adds to an atomic static could
find it gone. Those ran in a key's destructor, after the thread's function returned, so they moved to
its end.

## Waiting without a futex (T-0846; 2026-12-23)

Where there is no futex, on macOS and the web, a waiting thread yielded its core and looked again, which kept
one busy. It sleeps on a condition of its own, in a list by the word waited on.

## A parameter given on to a thread, and a closure a block calls (T-0897, T-0929, r346; 2026-12-23)

`both(&WORD)` raced where `both` gives its parameter to a `parallel` block. A clause was not an option:
§22.12 leaves what another thread only reads out of `lends`, by design, and a rule for one kind of
static is no reason to change that. So it is found from the bodies, as which `Rc`s a call writes is
(`thread_reads.rs`). It takes a ties walk of every body, so a program with no thread-local static of
its own, or nothing `parallel`, skips it.

Its tests showed that a closure called in a `parallel` block was checked against nothing. The
rule was there in §22.7 for one given to a call, and did not hold either, for a `view fn` parameter:
`points` was asked before `holds_view_fn`.

## A lock's guard is read where its value may be (T-1161; 2026-12-25)

`MutexGuard<T>` had no `impl` of `Send` or `Share`, so its fields answered, and its field is a `&Mutex<T>`: right for the
lock and wrong for what the guard gives out. A lock asks that a value may move between threads; a guard gives `&T`, which
several may read. So it has the two `impl`s written by hand. "Never" is an `impl` bound by a trait that no type has, rather
than a new form for a negative `impl`, since `std` alone needs it, here.

It is `Share` still where `T` is: a thread that holds a lock for a whole `parallel for` over what it guards is ordinary code.

## What a closure on another thread captured, and does (T-1162; 2026-12-25)

§22.7 had both rules and nothing asked them, since every check of what crosses reads a type, and a `view fn`'s says nothing. Three
answers were weighed. A `Send` in the function type, as Rust has, would be written on every `view fn` a job system takes. Refusing
every closure in parallel code would refuse the ones that are right, which is most. So the closure is found: `lends` already puts
the caller in charge of what a function gives a thread, so the body that writes the closure is always the one that is asked. What
that leaves is a closure that comes out of another function, which is refused.

## A handle given to a thread is read by two (T-1163; 2026-12-25)

§22.4 said that an `Rc<T>` crosses as its `T` does, by value where `T` is `Send`. For a value that is right, since who gave it has it
no more. For a handle it is not: a clone of it may be anywhere. D-0165 had already said that only a body writes an `Rc`'s value;
it is the reading that needs `Share`.

## A thread's own static of what the main thread owns (T-1164; 2026-12-25)

A `#[thread_local]` static needs no `#[main_thread]` of whoever touches it (§22.5), and nothing asked what it holds. Its value is
built and dropped by each thread, so it is held where it is declared, as a field's default is.

## The main thread's rule, asked of the instances (T-1160; 2026-12-25)

`spawn(churn<Window>)` dropped a `Window` on another thread: a generic body is checked once and says nothing of its `T`.
Two other answers were weighed. A bound the generic writes, `T: Send`, would have been asked of every function that has a
`let x: T`, for the few types whose `drop` is the main thread's. An error in the generic body at its instance would have
broken the promise that a generic's errors are its caller's to read (principle 4). So the instances are asked, and the
error is at the text that chose the type.

The pass looks for one thing, a value built at its default, because that is the only way an instance comes by a value of a
main-thread type that the checker has not already held. It runs only in a program where some type has such a `drop` or
constructor, and only when the checker had nothing to say of the main thread.

## Jobs with dependencies are dropped (T-0444; 2027-01-01)

A function with its own `parallel` block, called from a `parallel` block, already runs a step as soon as the two it needs are done, beside the rest (the owner, 2026-12-31). §22.3 has the example: 908 ms against 1,224 ms, timed with sleeps.

## A `parallel for` alone ran on one thread on the web (T-1627; 2027-01-01)

Found while planning `parallel(n)`. `dz` looked for two of the three ways generated C starts a thread, so a web program with no thread but a `parallel for` was built with none.

## `parallel(n)` (T-0474; 2027-01-01)

r560, D-0288. The number is a local that the checker puts before the statement, so the analyses see a `let`; a `For` and a `Parallel` keep the local, and only the lowering reads it. In the run time a limited block is `n` jobs that share a counter of the calls left.

## `parallel for … into` (T-0443; 2027-01-01)

r565, D-0289. The checker writes it out as loops and calls that the later phases know (`check/parallel_into.rs`, whose head shows what):
a `parallel for` over a list of one place for each range of the passes, whose body makes the thread's own, walks one range, and puts what
it made in its place; then a call that merges them in order. So the two reference checkers, placement and both backends needed one thing
between them, `For.one_of`: the inner loop's passes are one range of several, walked on this thread.

- **The thread's own is a local**, not the place in the list: two threads adding to neighbours in an array would share a cache line.
- **The number of ranges is asked once**, by `parallel_ranges`, before the list is made, and the inner loop cuts its passes as
  `dz_parallel_range` does.
- **Measured** on Windows, a million units: a loop that computes is about five times faster than the plain one, and one that clones
  names into a list is no faster, for their memory (T-1643).

## A field built on the main thread only (T-1644; 2027-01-01)

r566. The checker writes the default of a field whose type has a constructor of no arguments, and then held it to the rule of a written
one. It is now asked of where it is used, in three places:

- a literal, a union's variant, a `let`, a static and a `clone`: in the checker, `note_default_ctors`, which no longer leaves those fields out;
- a constructor: in `dz_mono`'s `main_thread::constructors`, once every body is there, since which fields its opening statements build goes by
  the defaults of the fields after them;
- an instance of a generic: `main_thread::through_unwritten`, which follows the defaults that nobody wrote.

Which fields a constructor builds by its opening statements was written twice, in `dz_c` and in `dz_flow`'s steps, and the two did not agree on a
default such as `2 * 3`. It is one now, `crates/dz_flow/src/opening.rs`, and an empty container of `std`'s after the field no longer counts
as code that must run first.

## An event on many threads (T-1662, r571; 2027-01-02)

A web server's handler runs on each of its threads, and an event was the main thread's alone, lent `&mut`. An event is a trait of one function, so lending it `&T` and leaving out the mark gave all the rest: what a handler may touch, and that the library may not call a `&mut` one while threads have the state. What was
missing was the reload. New code goes in between two ticks, and a server's tick would never end. Ending it every few milliseconds to ask would stop all threads each time, so the threads ask, `Program::should_return()`, and come back only for something.
