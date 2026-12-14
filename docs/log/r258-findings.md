# What the specification's rewrite found

The specification was rewritten to be read on 2026-12-12 (r258), and the tour with it. Running
every sample in both with `dz` found programs the compiler gets wrong, refuses or accepts
against the rules, written down as T-0568 to T-0605 and put first in the 0.5 plan. What was
fixed, newest first.

## The sanitizer job fits its runner again (T-0643; 2026-12-14)

From T-0577 on, CI's sanitizers job ran its runner out of memory: a debug build's trace frame
in every function, with full `-g` and `-fno-sanitize-recover=all`, took clang 7.7 GB on one
program's C. The sanitizer builds take line tables only now, which is all a report needs,
and the same C takes 324 MiB.

## A virtual method may name its receiver's home (T-0634; 2026-12-14)

D-0170, the user's call: `self@home` on a `virtual`, `override` or abstract type's method is
accepted whatever the base owns, as a trait's `self@home` is, so a `Fixture` that owns nothing
can promise it for a `Chest` that does. The base's own body is not held to returning there
(DZ0422), since it can return nothing of its own.

## DZ0430 and DZ0424 name an index or a lock (T-0633; 2026-12-14)

Two worlds each writing through `Rc`s of their own are refused side by side, as D-0164 has
it: one constructor's `Rc<Band>(…)` is one birthplace for both. The user kept the rule and
left the ownership idea open (D-0169). The help names the ways out, and DZ0430's note, which
was older than D-0164, says its rule.

## DZ0414 names `@*` for a result anywhere under its place (T-0635; 2026-12-14)

`fn table() -> &List<i32> in TABLE { return TABLE.get() }` was refused with "this points into
`TABLE`, and the signature says `in TABLE`". The refusal is D-0155's: `in TABLE` is its own
bytes, and a `Once`'s `get` is anywhere under it. The message now says that and gives `in
TABLE@*`.

## A `for` over an array it made drops it (T-0642; 2026-12-14)

`for &child in [a, b]` walked the array a temporary held and never dropped it; only a
consuming loop did. The loop owns an array that is no place's now. Found by running a fixture
with `DZ_REGIONS=0`, where the boxes the array held are on the heap.

## A `void` function's last call drops its value (T-0637; 2026-12-14)

`fn f() !-> void { …; seven() }` did not compile: the block's last expression was lowered as
the function's value, into a `dz_out` a `!-> void` body has not got. In a function returning
`void` it is a statement now.

## A `null` default for a `Box` or an `Rc` is its null (T-0636; 2026-12-14)

A default argument inlined at a call wrote C's `NULL` for `null`, a pointer where a `Box`'s
struct is taken, and the C did not compile. It is lowered from its type, as a written `null`
is.

## An `if let` binding drops what it moves out of a local (T-0640; 2026-12-14)

The roguelike leaked the name of a goblin chieftain an ally struck. `if let s = striker`
moved the optional out of its local into a temporary, and the binding was dropped only for
an optional whose C is not a bare name, the same mistake as T-0639's `switch`. Both ask the
Dazzle expression now, through one `names_place`.

## An error passed on from a call on the heap is moved where the caller keeps it (T-0638; 2026-12-14)

The roguelike's formula reader leaked the message of every error it passed on with `or
return` from `read_sum`, whose result is on the heap: the error was made there too, and the
caller, which keeps errors in its region, never freed it. T-0617's rehome now runs whenever
the call was placed anywhere but the body's own result placement.

## A `switch` drops a value it owns (T-0639; 2026-12-14)

The roguelike's hall of fame leaked every piece of news its keeper's thread sent:
`switch rx.recv() or unreachable` took the `or`'s temporary, a bare name in the C, for a place,
and never dropped it. The switch now asks the Dazzle expression whether it is a place.

## `or` on a list's element of a value that is not plain is refused (T-0641; 2026-12-14)

The roguelike found a double free in safe code: `let f = found[i] or return` on a
`List<Formula?>` copied the formula's bytes out and dropped them twice, hidden whenever regions
are on. §9.4's rule was right; the checker asked whether `Formula` can be copied, which its
`String`'s own `copy` made true, rather than whether it is plain data, which D-0106 made the
only kind read through a reference. Now `DZ0402`, as `let f = found[i]` already was.

## A debug build's panic prints the stack (T-0577; 2026-12-13)

§9.8 and §16.4 promised a stack trace in debug, and a panic printed its message and location
alone. The user wanted it built, printed always, each frame by its Dazzle function and line.
A shadow stack does it: a frame linked at each function's entry, unlinked at each way out, and
each statement's line stored, in a debug build only, so it needs no debug information and
works under every C compiler. An optimised build is unchanged.

## An identifier not in NFC form is a warning, with a fix (T-0631; 2026-12-13)

§2.4 said the formatter warns, which it cannot: it only changes layout (invariant 10). The
user kept names compared by exact code points, and the warning is the lexer's, `DZ0113`,
with the NFC form as a certain fix. `unicode-normalization` is new in `dz_lex`.

## `@(...)` is said to be unbuilt, in one error (T-0632; 2026-12-13)

§15.3's choice of a C++ overload by signature was never built, and `describe@(i32)(7)` was
`DZ0201` at the `@`, plus a cascade to the end of the file inside a macro's arguments. The user
left it unbuilt until a library needs it; §15.3 says so, and the parser says it once, DZ0223,
stepping over the signature.

## A branch a compile-time query rules out is not emitted (T-0630; 2026-12-13)

§8.3 said so; the C had `if (true)` and both branches, which TCC keeps. The lowering now
decides such a condition for each instance and writes only the branch it takes. A comparison
of `size` stays the C compiler's, since `dz_c` has no layout of its own; §8.3 says which
conditions fold.

## A name in a format string is one error, with a fix (T-0629; 2026-12-13)

`println!("{x}")` was two `DZ0526`, the name and the count it threw off, against invariant 6.
The user kept interpolation out (§12.9); the name is now reported once for the string, and its
certain fix writes `println!("{}", x)`, passing every name in its placeholder's place.

## A value compared with itself is a warning (T-0622, DZ0923; 2026-12-13)

`x == x` went to C as written, and clang and gcc warned through `#line` at the Dazzle line,
which invariant 7 forbids. The user chose Clippy's way (`eq_op`): Dazzle warns, DZ0923, with
`x.is_nan()` as the help on a float, and the C is the answer, `true` or `false`, wherever C
would have compared with its operator. A float is compared as written: `f == f` is false for a
NaN, and neither compiler warns about it.

## A literal `let` in a block takes the block's type (T-0627, r276; 2026-12-13)

T-0475 typed `let w = 2` by its first use, and a block's value was not one: `{ let w = 2; w }`
beside a `usize` was DZ0514, found while T-0626 was written. The block now stands for the
bindings its value reads, as `t + 1` already did, so the type wanted of it reaches them on the
body's second check.

## A free function's clauses place what it is given (T-0579; 2026-12-13)

§6.7 said a caller places by a function's `sends` and by a result `in` a parameter's home;
only a method's `sends v to self` did. A value given to `keep(&mut names, name)` (`sends name to
names`) or to `longer(a, b) -> String in (a@home, b@home)` went to the heap, "passed to". The
proposer now stores the first in the local lent `&mut` and sends the second where the
result goes; the region check, which sank every by-value argument it could not follow, now
follows those two. Through `longer` neither argument is stored directly, since one is
dropped: in a loop that would leave a dropped string in the region on every pass, which the
corpus check caught on the first cut.

## An `or` only read is not a write (T-0561; 2026-12-13)

`guard_writes` read only types: an `or` on a handle reached through `&mut` gives a `&mut`
(§14.5), so it counted as writing the `Rc`'s value, and the roguelike's `parallel for` over
its games refused `g.act` until five `(&me.breed or unreachable)` borrows said otherwise. It
now follows each such `or`'s uses, through a `let` too, and counts only a use that can write.
The five `&` are gone. Not a language change: §22.4 already said a write is one made through
a handle.

## An optional reference is one pointer (T-0573; 2026-12-13)

§9.3 and D-0138 said `(&T)?` is one pointer, null for none; the C wrote `{ bool has; T* value; }`.
The niche T-0381 made for function pointers now covers a reference C holds as one pointer
(`Gen::niche`), so every optional reference in a struct, a list or a map's `get` is half the
size. The first cut cost `words` and `ecs_frames` 1% in instructions with clang: the flag
had been a constant `true` that clang folded after inlining `get_mut_str`, and a pointer
built as `&m_values[slot]` it could not prove non-null. `DZ_ASSUME(p != NULL)` where a
reference becomes an optional one says what the compiler knows, and clang is back to the same
count on every program. Reflection keeps calling it an optional. Measurements in the task.

## A block is a value (T-0626, r275; 2026-12-13)

The user's call: keep `{ … }` as a value in ordinary code, which the parser and the checker
already allowed, and which T-0621's `expr` expansions are, and say so in §10.7. No compiler
change. The rule's cases are pinned in the `typed` and `typeerrors` pair (a value, a moved
`String`, a nested block; no last expression and a wrong type, `DZ0501`) and in the errors
corpus (a reference into the block's own local, `DZ0413`). The task records one gap seen on
the way: a literal `let` in a block does not take the type the block's value is wanted as.

## An error owns its message (T-0617; 2026-12-13)

`Error` was a built-in type, `dz_Error`, whose message `error(...)` formatted into one of four
`_Thread_local` slots in the C runtime, with a stamp the read checked: the fifth error took
the oldest slot, so a `List<Error>` read back the wrong text, and a message copied into
another error was never checked. It is now `std`'s struct, `core/error.dz`, `{ code: u32,
message: String, location: SourceLocation }`, found by `lower_path_type` as a prelude
declaration when nothing in scope is named `Error`; `BuiltinTy::Error`, the slots,
`dz_make_error`, `dz_checked_error`, the runtime's own formatter for them (`dz_sink`,
`dz_fmt_arg`, `dz_write_spec`) and DZ0435 are gone.

- **Checking** (`error_call` in `dz_check`): `error(code?, "…", args…)` is a struct literal
  of `Error`, its message `format!`'s expansion of the rest, its location `#location`, inside
  the `error` builtin, so the message takes any `Format` argument.
- **Placing** (`dz_flow`'s `placement.rs`): `holds_allocator` says a fallible type holds one,
  so every `!->` function takes a result placement (`result_functions`). A call is placed
  where its value goes. For a value that owns nothing, `error_fate` places it by where its
  error goes: where `{ e -> … }`'s binding goes, the pass's region for an error the clause
  drops, and with `or return` the caller's placement, in a loop too: such a call builds its
  error only as the body leaves, so the proposer and the region check both let it be made
  on every pass (`error_returned_at_once`). Placed in the pass's region instead, as a first
  version did, `json` opened four regions it had not, one each pass. `fate_as` joins a
  value's and a bound error's fates (`both`). The ties walk follows the builtin's value
  instead of sinking it, and counts an error the clause stores first as kept on each pass
  (`stored_in_order`, split out of `stored_after_let`).
- **`or return` from memory the body frees** (`rehome_error` in `dz_c`): a call placed in a
  region, a shared region, a home or an arena of the body, because its value went there,
  hands its error on with the message copied into the result placement by
  `std::passed_message` (`core/passed_message.dz`), once, on the failing path. Placing
  such a call in the caller's placement instead, as a first version did, sent each pass's
  value of `let v = self.value() or return` in a loop to the heap, in `json` and `expr`.
- **Lowering** (`dz_c`): the out form's error is `std_Error*`. An `or` drops an error its
  clause does not bind or pass on, and a bound one at the clause's end, except where the
  call was placed in a region that frees it whole and nothing writes the binding
  (`writes_local`). The moves check revives an `or`'s binding, so a loop's second pass is
  not a use after a move.
- **An error's message is a cold function** (`cold_text` in `dz_c`): `error(…)`'s
  `format!` is lifted, as a cold `panic!` message already was (`cold_message`), into a
  `DZ_COLD` function given its arguments by pointer, this body's result placement and
  where the text goes. Written inline, the failing path of `json`'s `Parser::expect` held
  a 600-byte `Formatter` and its calls, clang stopped inlining `expect` and `text_of`, and
  `json` ran 3% more instructions. `self_contained` now follows the block the `Formatter`
  is in.
- **A location no `#location` made** (`default_value` in `dz_c`'s `glue.rs`): a field's
  default was a null pointer, so `S{}.loc.line` crashed in safe code, on `master` before
  this too; it is now `&dz_loc_none`, the runtime's location of no place. `Error{ code: 3
  }` made it easy to reach.
- **A refused type is not reported again by a format string** (`check_format_args`): a
  value whose type has a refused part, `parts.peek()` of a refused `BinaryHeap<&str>`, is
  passed over, as `error(…)`'s own check did (`tests/errors/refused_type_reported_once_in_error.dz`).
- **`format!` of text alone** (`format_macro`): when every placeholder is a `str` or a
  `String` with no spec, the text is reserved once at its length and appended piece by
  piece, with no `Formatter`, which zeroes 600 bytes and makes three calls. Every such
  `format!` gains, not only an error's.

Measured on Linux (x86-64, optimised, median of 7 alternating runs; not measured on Windows),
a loop of 5,000,000 passes, nine in ten making an error naming the bad text: the slots 70.7
ms, 1.95 G instructions; placed, 90.3 ms (+26%), 1.71 G instructions, faster than Rust's
98.0 ms with a `malloc` each. Over the bench suite (`bench_ab --instructions`, table in the
task) nothing is worse: `json` runs 0.7% fewer instructions, and `expr`, which fails on
purpose, 0.6% more. Peak 9.2 MiB in every version. `tests/run/error_ring` keeps six
errors in a list and reads them all, where it panicked; `tests/run/error_owned` keeps long
messages made on every pass, propagates them through two calls, builds one from a `String`,
stores one in a struct, writes one by hand and hands one to another thread; both are clean
under valgrind, as are scratch programs for each `or` form.

## A derived struct that adds fields implements Eq itself (T-0619; 2026-12-13)

`impls_of` in `dz_check`'s `impls.rs` took a base's implementations for a derived type with
only `Drop` and `Copy` left out, so `Vec2`'s `Eq` answered for a `Vec3` without seeing `z`.
`#[not_inherited]` is now an attribute on a trait (`dz_resolve`'s attribute list, which
refuses it anywhere else, DZ0315), kept in `TypeTable::not_inherited`, and a marked trait's
implementation is skipped for a base the type adds fields to, which is when the type's flat
field list is longer than the base's. `std` marks `Eq`, `Ord`, `Hash`, `Clone` and `Format`.
The errors that ask for the trait, `==` (DZ0531), a bound (DZ0531) and `{}` (DZ0527), say
the base's was not inherited and why, through `not_inherited_from` and
`not_inherited_help`, and for `Eq` show the implementation to write. That one calls
`Vec2::eq(self, rhs)`, which needed `trait_fn_call` to take a trait method with a receiver
on a concrete type (`type_trait_method_call`): the receiver is converted to a reference to
the named type, an implicit `Cast` the C lowering writes as a pointer cast, so the base's
implementation runs and not the derived one calling it. `Hash`'s doc comment no longer says
floats fail it because `NaN != NaN`, which T-0620 changed. `tests/run/not_inherited` holds
a set of two `Vec3`s that differ only in `z`; `tests/workspace/typed/src/not_inherited.dz`
the struct that adds no fields, a program's own marked trait and an unmarked one; the
typeerrors file `==` on a struct that adds a field, and the attribute on a struct.

## An `expr` macro's expansion binds its captures (T-0621; 2026-12-13)

`dz_parse::parse_expr`, which reads an `expr` macro's expansion and nothing else, now takes
`let` statements before the expression and makes them a block whose last expression is the
value, the `ExprKind::Block` an `if` arm already is; the expander's hygiene keeps the
`let`s apart from the caller's names, as it does a `stmt` macro's. The checker already gave
such a block a value. The flow pass did not let it go: a block's value read from one of its
own locals, `{ let q = 4  q }`, kept that local as its place, so `&` of it, which
`println!` takes, was `DZ0413` as the local dropped. `block_scope` in `ties/body.rs` now
drops a dying local from the value's places, since the value is copied or moved out first;
a view into the local still dies with it. That was a bug in ordinary code too, where a
`{ … }` block is a value though §10 does not say so. `tests/run/macros` binds `max!`'s
captures and counts the calls, keeps `max_twice!` evaluating twice, reads a caller's `a`,
uses an expansion as an operand, and binds two `String`s by reference.

## A float's `cmp` puts NaN last (T-0620; 2026-12-13)

A float's `cmp` was `(b < a) - (a < b)`, which calls a NaN equal to every number, and its
`eq` C's `==`, so `sort`, `BinaryHeap` and a `T: Ord` body ordered a list holding a NaN by
where the NaN was. `primitive_trait_call` in `dz_c`'s lowering now calls two runtime
functions, `dz_float_cmp`, the same expression plus `(a != a) - (b != b)`, which is 0 unless
exactly one side is NaN and needs no branch, and `dz_float_eq`, `a == b || (a != a && b !=
b)`. A `<` on a `T: Ord` was already a `cmp` (`comparison_through_trait`), so the heap's
`m_items[parent] < m_items[at]` takes the new order in an `f64` instance; the operators on a
float are untouched. `tests/run/float_order` sorts five floats with the NaN first, in the
middle twice and last, pops a heap, finds the largest by `>` on a `T: Ord`, and prints the
operators beside the traits. §11.2 says it, r270.

## A moved-from value is never dropped (T-0618; 2026-12-13)

D-0116 made a moved-from value's `drop` "always safe" because the move reset it, and D-0143 moved and dropped a returned local so that no C++ compiler's copy elision could change a program's output. Both held only for a `drop` that tests a field; a guard with no fields, `struct Zone {}` whose `drop` ends a profiler zone, ran it twice when returned from the function that made it. The user chose Rust's rule (r269): a program's `drop` never runs on a moved-from value.

`dz_c`'s lowering now finds, once per body (`find_moves`), every `move` of a local, or of a field path of one, whose type has a `drop` of the program's in it (`drop_is_std_only` false), and gives each such part a `bool` flag, a fresh `live_N`. `drop_local`, which every local's drop registration now goes through (a `let`, a parameter, a tuple part, an `if let` binding), declares the flags as set and enters a `PARTS` scope entry, whose statements `drop_parts` builds: the whole drop under its flag, or, for a value a field was moved out of, its parts one by one in `Gen::drop_order`'s order (the order `make_drop_glue` drops them), the moved one under its flag. A move clears its flag (`clear_moved_flag`); an assignment drops only what is there and sets the flags again (`flags_under`). `std`-only drops keep the old way, reset and a drop that `moved.rs` elides. With the C++ backend gone, D-0143's reason went too: `returned` hands any returned local over without dropping it, and `nrv_local` builds one with a program `drop` in its caller's place. Where the move is not conditional gcc and clang fold the flag; the flags are `(void)`-read so a path ending in a panic leaves no unused-variable warning.

`dz_flow` refuses a field moved out of a value whose type has its own `drop`, or a base's, or is a C++ class (`DZ0440`, `refuse_move_out_of_drop`), as Rust's E0509 does; nothing in `std` or `examples/` did it. Tested by `tests/run/moved_drops`, every shape a move takes with each drop printed, and `tests/flow/move_out_of_drop.dz`.

## An `own` field takes only a pointer nothing else owns (T-0616; 2026-12-13)

§6.3 made a store into an `own` field an ordinary assignment, so `Person{ h: a.h }` gave one pointer two owners and both `drop`s freed it, with no `unsafe`; a project built against r265 aborted with "double free detected", as it did for a getter's result, `person_partner`'s, stored as an owner. The checker's `own_store` now runs where a struct literal or an assignment stores into a `Ty::OwnPtr`, and needs `unsafe` (`DZ0528`) unless the value is `null`, an `unsafe { … }`, `std`'s `take` or `replace` of an `own`, a call to a function its recipe lists in the new `owns` key (`FnSig::owns_result`), or an implicit conversion of one of those (r268). A header cannot tell a creator from a getter, so the recipe says; `not_pointer` holds an entry to a function the header declares, returning a pointer. `borrows`, the opposite list, was put to the user and refused, since a getter left out of it would still free twice. What it cost: `std`'s `List` and `Deque` each store a fresh allocation through a local, now `unsafe { fresh }`; the other four `own` fields there were already filled inside `unsafe`; `examples/ownership` takes `take`'s memory three times, each now marked. Tested by `tests/errors/own_field_takes_no_copy.dz`, `an_own_field_takes_what_owns_lists`, and the typed/typeerrors pair.

## A C string is a pointer C may keep (T-0615; 2026-12-13)

§15.2 counted a C string as a value, so `sqlite3_bind_text(stmt, 1, format!(…), -1, none)` was safe with no recipe, and SQLite read the freed `String` later. A foreign signature now carries `text_unsafe`, set for a function with a `const char*` parameter from a library no recipe vouches for, or one `keeps` lists, and `check_args` refuses each argument that is not static text: a literal, a `const &cstr` or `const &str` (r267, the user's call). A function in `keeps` whose only pointers are text is checked that way too, so `InitWindow` keeps taking a literal title; one with another pointer stays `unsafe` as a whole. In the importer a C string inside a struct passed by value, or behind an alias, counts as a pointer. Only `breakout` and `roguelike` met it, 17 `DrawText` and `MeasureText` calls given a `String`'s text; the three raylib recipes now vouch with `keeps`, read from raylib's source: `InitWindow` and `SetWindowTitle` keep the title in `CORE.Window.title`, which the Win32 backend reads again, `SetAutomationEventList` the list, and `LoadMusicStreamFromMemory` the data its decoders stream from. Tested by `text_from_a_string_is_a_pointer_c_may_keep`.

## An `unsafe fn`'s body is checked like any other (T-0613; 2026-12-13)

From the review of the spec for safety holes after the Reddit review of the 0.4 docs. An `unsafe fn`'s body was an `unsafe` block, so nothing marked which of its lines vouched for something, a raw dereference added by mistake was accepted, and every `or unreachable` in it was an assumption in optimised builds. The checker, the ties check and the C backend now start such a body at no level of `unsafe`, and `DZ0528` there carries a note saying why (r266, the user's call: an error, not Rust 2024's warning). `std`'s ten `unsafe fn`s, in `rc_block`, `hash_map` and `reflect/type`, wrap each operation; the C they make is unchanged, a block being a scope. `overflow_wraps_and_unreachable_is_assumed_only_in_unsafe` now has an `unsafe fn` whose bare `or unreachable` stays checked.

## A location is its constant's address (T-0625; 2026-12-13)

T-0576 gave `index` a `loc: SourceLocation = #location`, and with g++ `ecs` ran 61% slower: a location was a 24-byte struct, and `List::index`, inlined into a hot loop, passing it on to the panic it may make had g++ write it into the call's argument area on every pass. A location is now held in the C as its constant's address, `dz_loc`, and its fields are read-only (r265, the user's call). With g++ `ecs` is back to 2,751 million instructions, and most programs run 1 to 11% fewer; `words` and `load_once` run 2% more from g++ allocating registers differently, accepted as exceptions.

## A pass's own values in its worker's region (T-0624; 2026-12-13)

What a `parallel for` pass made in its own body went to the heap, even what died with the pass, while what its callees made went to the worker's regions. It is now placed as any loop pass's, in a region the worker opens per pass; only what is kept past the pass keeps the heap. No bench program moved.

## A struct's hidden fields named (T-0602; 2026-12-13)

§7.3 promised C's layout and was silent about the owner-arena pointer a struct may hold. It
now names both hidden fields (r264). Keeping that pointer out of a struct C sees waits for
`#[export]` (T-0083), before which nothing the compiler can see crosses; the padding warning
is T-0623.

## A clone assigned to a local; where a pass's values go (T-0604; 2026-12-13)

`kept = other.clone()` was copied to the heap, unlisted. A copy assigned to a local is now a
placement site, as one a `let` takes is, so it goes where the local lives, and to the heap
only when the placement rules send it there (a loop, a result). §22.6 now says where a
`parallel for` pass's values go: its own body's on the heap, its callees' in the worker's
regions.

## `a & b == c` needs parentheses; the built rules settled (T-0599; 2026-12-12)

The rules the spec had proposed and the compiler built are settled as built (D-0168, with
D-0114 and D-0117). `a & b == c` is `DZ0222` now, with a certain fix that parenthesises the
operand as Dazzle read it; the parser tells a bare operand from a parenthesised one by what
`parse_expr_bp` built itself, and the formatter writes the parentheses back, since the tree
does not keep them. `try_alloc` and what the check of the five unchecked rules found went
to the user.

## An index panics at its line (T-0576; 2026-12-12)

An out-of-range `List` index panicked at `<std>/collections/list.dz`, not at the line that
indexed. `Index::index` and `IndexMut::index_mut` now take `loc: SourceLocation = #location`,
as `Slice::cut` does (r262), and `List`'s and `Deque`'s checks pass it to their panics. An
imported C++ `operator[]` keeps its own signature and still builds.

## Two functions compare (T-0612; 2026-12-12)

`f == g` on two function values checked clean and failed to build. Two plain functions now
compare, equal when they name the same function (D-0167); a `view fn`, which may hold a
closure, is `DZ0922`, and functions have no order.

## Six more reserved words (T-0585; 2026-12-12)

`collect` was reserved in the spec and a name to the compiler. It is reserved now, and so are
`try`, `final`, `match`, `catch` and `throw` (D-0166): the first two for what they may yet be,
the last three because other languages spend them on what Dazzle writes as `switch`, `or` and
`error(...)`, which the error says.

## What the profiler leaves out, said as it is (T-0598; 2026-12-12)

§16.7 said the profiler leaves out the functions the C compiler inlines. It cannot know them:
it leaves out the small ones and `#[inline]` ones, in every build, which an optimised build
copies to be inlined. The spec says so.

## A short `String` on 32 bits (T-0603; 2026-12-12)

§14.2 said a `String` keeps up to 15 bytes inside it, which is so on a 64-bit target. On a
32-bit one, the web among them, a `String` is 16 bytes and keeps 7. The spec gives both.

## Principle 1 says where memory comes from (T-0601; 2026-12-12)

Principle 1 said "if a line of Dazzle allocates, it says so", which compiler placement made
untrue: `xs.push(v)` allocates and names no allocator. It now says you can always see where a
line's memory comes from, which the editor and `dz placements` show.

## An array of `String`s lent as a slice (T-0581; 2026-12-12)

`count(&names)`, `names` a `[2]String` and `count` taking a `&[]String`, was DZ0402: the
checker read the array out of the reference, which moved it, since `&[2]String` was not
assignable to `&[]String`. It is now, as §5.3 says, and inference looks through the
reference, so a generic `&[]T` takes it too. The C backend already sliced a reference to an
array; it needed nothing.

## An `Rc` is not `Send` because it is an `Rc` (T-0592; 2026-12-12)

Sending an `Rc<i32>` to another thread said "its field `m_header` holds a raw pointer", a
private field of `std`'s. It now says the `Rc` itself is to blame, its count not being atomic,
and a path through `std`'s types names only fields the program can see.

## Why two `Rc`s are one value, said as D-0164 has it (T-0591; 2026-12-12)

`DZ0424` and three other diagnostics noted that "any two `Rc<T>`s may hold one value", which
D-0164's birthplaces made untrue. One note now says why these two may: a clone, or kept where
handles are not told apart. `DZ0424`'s label no longer says the call writes "through a handle
of its own" when it was given the handle.

## `construct` takes one value (T-0588; 2026-12-12)

§14.3 wrote `construct(dst, args...)`, a spelling never built: `construct` takes the
storage and one value, or the storage alone for a value at its defaults. The spec now says so,
and that a constructor's arguments go to the constructor, `construct(dst, T(a, b))`, which
`DZ0504`'s help now offers for a third argument.

## A loop over a literal's words (T-0580; 2026-12-12)

`for word in line.split_whitespace()`, `line` a literal, was DZ0436: the iterator is in `line`,
and a `&str` local that views no place was taken for one whose views are not known. It views
static text, which nothing kills, so the loop is followed and its words hold nothing that
dies. `lines()` was refused the same way and is accepted with it.

## A type ending in `?` or `>>` ends its line (T-0583; 2026-12-12)

`let mut x: i32?` and `let mut xs: List<Box<Node>>` took the next line into their statement:
the lexer writes no terminator after `?` (kept for Rust's `f()?`, which is reported) or `>>` (a
shift), as tokens that may continue a line. The parser knows better once a statement is whole,
a consumed `?` or `>>` having closed a type, and ends the statement where the file's line
ends, as it did after an open range.

## One mistake, one error, in four more places (T-0590; 2026-12-12)

Four mistakes each gave more errors than one (invariant 6). A fallible call bound with no `or`
gave `DZ0510` and then `DZ0527` wherever the binding was printed: it is bound as its success
would be now. `xs.get(0) == null` gave `DZ0501` and `DZ0514` on the one token: the comparison
is quiet when the literal has spoken. `println!("{}", max!(hp, "seven"))` gave the comparison's
`DZ0514` and then `DZ0527` for the `void` of an `if` whose arms disagree: an argument already
wrong inside is not refused again. And `fn own(&self)` in a struct, an `impl` or a trait gave
four, the parser reading `own` again as an `own` field: a keyword before the parameters is
taken as the name it was meant to be, with one error.

## A `decl` macro written `name!` is told its spelling (T-0596; 2026-12-12)

`point! Here`, a `decl` macro written as an `expr` one is, was the parser's `DZ0201`, "expected
`(`": the parser cannot know a macro's kind. In a statement's or a declaration's place it reads
the line as `#point` would be read and leaves the call to `dz_macro`, which says `DZ0610` for a
`decl` macro and the same `DZ0201` for any other kind.

## An operator on an unbounded `T` is told to bound it (T-0593; 2026-12-12)

`a > b` on an unbounded `T` said "implement it: `impl Ord for T { … }`", which cannot be written
for a type parameter. Its help adds the bound, `T: Ord`, now; a named type's is unchanged.

## DZ0511 says how to make a `cstr` of a runtime `str` (T-0595; 2026-12-12)

`s as &cstr` on a runtime `&str` said it "cannot become a `cstr` yet" and that the copy it needs
"arrives with the stdlib's `String` (M12)", which arrived long ago. The help says to write
`String(s)`, passed as it is or borrowed with `.as_cstr()`, as §5.3 does.

## A recipe named like std's own is told so (T-0594; 2026-12-12)

A project's `[cpp.libs.libc]` was refused as a second recipe with "first declared here" on
`<std>/collections/binary_heap.dz:1:1`: `std`'s recipe is made by the compiler, and its module's
manifest is its first source. The error says the name is the standard library's now, at the
project's recipe alone.

## The xor help offers nothing that does not parse (T-0597; 2026-12-12)

`a ^ b` is read as the xor it was meant to be, with a help that said `^` before a value takes
its address, `^x`, which does not parse. The help names `^^` and the postfix `p^` alone now.

## A `List` element bound by value is DZ0402, as every element is (T-0589; 2026-12-12)

`let s = names[0]` on a `List<String>` was `DZ0403`, a copy, where §6.4 names `DZ0402` for a move
out of an element, and where the same `let` over an array or a slice, or `names[0]` passed to a
call, was `DZ0402` already. The checker's `read_element` raised the odd one; it says `DZ0402`
and its reason now, and §11.2's sentence names it. Compiler work: no program changes meaning.

## Every construct against every shape it meets, built and run (T-0609; 2026-12-12)

`crates/dz/tests/shapes.rs` generates three programs, one per axis: every way out of a function
in every result type it can be written in; every drop shape on every inheritance shape, dying
seven ways; and every place a value lives (local, field, list element, `Box`, an inner block's
region) left every way it can be (move, `take`, `replace`, return, `push`). Each line it
expects is worked out from the spec's rule beside the generator, and each program is built with
clang and gcc, warning-free, optimised, with `--track-memory` and with regions off.

It found one bug: a struct whose only `drop` is a base's was moved as plain data, so a
moved-from `struct Sub : Plain` never ran `Plain`'s drop at its defaults, which D-0143 says
it does. `dz_c` leaves out a moved-from local's drop only where it runs nothing but `std`'s
code, and `drop_is_std_only` looked at the type and not its bases, as `needs_drop` did before
T-0569. `tests/run/base_drop` had pinned the wrong output and now prints the three drops.

## `&a` of a named array is a slice (T-0582; 2026-12-12)

`let b: &[]u8 = &a` was DZ0507, "temporary array", where `a` is a binding: the check asked
whether `&a` was a place, not `a`. It asks of what `&` borrows now; `&[1, 2]` is still refused.

## A string literal is a `(const &str)?` where one is wanted (T-0611; 2026-12-12)

A literal returned, bound, passed, pushed or stored as a `(const &str)?` was DZ0501: a literal
took `const &str` only where exactly that was expected, and a `const &str` read elsewhere
became a `&str`, and neither looked inside an optional. Both do now. The mismatch also spelt the
type `const &str?`; optionals of the `const` and C text types are parenthesised as written.

## `or unreachable` names its line (T-0575; 2026-12-12)

§9.4 says a failed `or unreachable` panics naming its line, and it printed only `panic: reached
code marked unreachable`: the runtime's `dz_unreachable` took no location. It calls
`dz_panic_unreachable` with the operand's location now, in every build but an optimised one
inside `unsafe`, where the path is assumed not taken.

## `or` on a `(&str)?` or `(&[]T)?` parameter is safe (T-0572; 2026-12-12)

`s or return` on a `(&str)?` or `(&[]T)?` parameter was DZ0418, "this pointer has no tie":
`dz_flow` still took both for the pointers `^str` and `^[]T` they replaced in r179 (D-0138).
They are a reference or nothing, as `(&T)?` is, which T-0323 had already taken out.

## A recursion with no way out builds without a warning (T-0578; 2026-12-12)

GCC and clang warned `-Winfinite-recursion` on the C of a function that calls itself on every
path, against the user's `.dz` line, and `cl.exe` has the same warning, C4717. Such a function
overflows the stack, a defined panic, so the warning is about a correct program: it is off for
each compiler, as `cl.exe`'s other warnings of that kind already were.

## `T::name` is built (T-0586; 2026-12-12)

§5.5's `T::name`, the type's source-level name, was typed by the checker and refused by the C
backend as DZ0801, a gap. It is a string literal of `dz_check::type_name` now, made at the
instance, so a generic's `T::name` names the type it was given.

## Defaults are trailing (T-0584; 2026-12-12)

§7.2 says defaults are trailing, and `fn early(a: i32 = 1, b: i32)` was accepted. A positional
parameter with no default after one with a default is `DZ0921`, a new code, once for each such
parameter. The parameters after a variadic one are passed by name and may come in any order,
so they are not held to it, as `typed`'s `weighted` shows. Nothing in `std`, the examples or
the corpus broke the rule.

## `(^T)?` is not a type (T-0574; 2026-12-12)

A pointer may already be null, so §5.6 and D-0138 make an optional of one no type. It was
accepted as a field, a parameter, a result and a `let`'s type. It is `DZ0907` now, the code of
the same rule for a `Nullable` type, with a message of its own and a help pointing at `(&T)?`;
`own ^T` the same. Written optionals were recorded for that check only when their inner type
was named or a parameter, so a pointer's never reached it.

## A base's fields are in scope in an `impl` block of the derived type (T-0610; 2026-12-12)

§7.3 puts a base's fields in scope unqualified in the derived type's methods. The resolver did
so for a method in the struct's body and not for one in an `impl` block, a trait's `impl` or
an `impl Drop`, where even a `pub` one was "cannot find value". `fields_of_type` adds the bases'
fields as the body does, and the checker judges which a method may read, as there: a private
one is T-0570's DZ0506.

## A derived struct does not see its base's private fields (T-0570; 2026-12-12)

§4 gives a private field to its struct's own methods and `protected` to those that inherit,
and a derived struct's methods read a base's private field three ways. `self.m_id` and a
literal's `m_id: 5` were checked against the derived struct, whose fields begin with copies of
its bases'; they are now checked against the struct that declares the field (`field_declarer`).
A bare `m_id` passed `dz check` and failed `dz build` with DZ0801, since the checker left it out
of scope and the name then fell through without a word; it is DZ0506 now. The help names
`protected` when the code is in a type that inherits.

## A number nothing types must fit an `i32` (T-0571; 2026-12-12)

`let d = 3000000000` wrapped to `-1294967296`: a literal no context typed was given `i32` in the
body's `finish` and never checked against it. It cannot be checked where it is written, since a
later use may type it (T-0475), so a finished body lists its literals still untyped that do not
fit, and each is DZ0502. A literal `as` converts keeps its whole value (T-0391), and one already
the subject of an error gets no second.

## A base's drop runs for a derived struct with nothing else to drop (T-0569; 2026-12-12)

`struct Sub : Plain`, where `Plain` has a `drop` and `Sub` has nothing of its own to drop,
never ran `Plain`'s: a leak of whatever the base owns. The drop glue already walked the bases,
but was gated by the checker's `needs_drop`, which looked at the struct's own `drop` and fields
only. It now asks `base_has_drop` as `copyable` did, so the type was already move-only and the
fix cannot drop a copy twice. `tests/run/base_drop` runs the forms, in the order §6.5 gives.

## `or return` in a function returning an optional returns `none` (T-0568; 2026-12-12)

A bare `return` reached through `or return` in a body whose result is an optional was lowered
to `return;`, with no value: undefined behaviour in safe code, which gcc 14 and clang 19 now
refuse outright (`-Wreturn-mismatch`) and older compilers only warned of. The caller read
whatever the result's memory held: `quarter(3) == none` printed `true` by luck, and `false`
with a `(&str)?` result. `return_value` in `dz_c`'s lowering now returns the optional's
`dz_none__…()` there, written through the out pointer when the result is returned that way, as
§9.5 says. `tests/run/or_return` passes a failure up from a `T?`, a `^T` and a `!->` call into
an `i32?`, a `(&str)?`, an optional large enough to go through a pointer, nothing, and a `!->`
function, once failing and once not.

## A sort given an order that is not strict stays inside the list (T-0614; 2026-12-12)

`List::sort_by` with `a <= b` read past the start of the list. The Hoare partition, which
sorts elements over `LIST_BRANCHLESS_SIZE` or ones that cannot move as bytes, scanned down from
the right with no bound, trusting the pivot to stop it by not being before itself; a `<=`
order says it is, so on a run of equal elements `j` passed the pivot, wrapped from 0, and read
`m_data[usize::MAX]` inside `unsafe`, reached from safe code. Found by a review of the spec for
safety holes after a Reddit review of the 0.4 docs. The scan is now bounded by `j > lo`, as the
one up is by `last`; every other loop in the sort was already bounded by its range, and every
split leaves at least one element behind, so an order that answers at random terminates too.
§14.4 says what such an order gives (r259): an unspecified order, every element still there.
`tests/run/sorting` sorts 40-byte elements by `<=`, by an order that always says yes, one that
always says no and a coin's toss, in six shapes, and small and move-only ones by `<=`; before
the fix it crashed. Not measured with `bench_ab`: the bound is one compare per step of a scan
that only large or non-relocatable elements take.
