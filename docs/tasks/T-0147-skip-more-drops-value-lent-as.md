---
id: T-0147
title: Skip more drops: a value lent as &mut, built by a trait method, or in a generic body
milestone: M22
status: open
kind: feature
area: ownership
---

Left out of [T-0118](T-0118-skip-drops-that-only-free-region.md), which skips a drop only where
it can prove the region frees everything the value owns, and answers "no" when unsure.

**What it is.** Four cases where a drop that only frees still runs, although the value is in a
region that frees it:

| The value | Why its drop still runs | What would let it skip |
|---|---|---|
| ~~lent as `&mut` to a function, `fill(&mut xs)`~~ | **done 2026-12-01**, below | follow the callee: whether it ever assigns its parameter whole, or hands it on as `&mut` |
| ~~built by a trait method, `c.upto(n)`~~ | **done 2026-12-01**, below | every implementation of the trait method builds whole ([`whole_functions`]) |
| built by a function value, `make(n)`, or by a trait's default an implementation inherits | which body builds it is not known at the call; the default's copy builds on the heap | below, "What is left" |
| ~~`format!`'s text, `let line = format!(…)`~~ | **done 2026-11-14**, below | the macro's value is judged by the site its text is |
| ~~in a generic body, `let tmp = List<T>()`~~ | **done 2026-12-01**, below | decide per instance in codegen, which knows `T` |

A container of values that own memory, `List<String>`, skips its drop since
[T-0145](T-0145-value-stored-into-container-built-where.md) when everything stored into it was
built in its region; what it still misses is in
[T-0149](T-0149-stored-values-left-on-heap-map.md).

**Why it matters.** Each case keeps work at scope exit that the region's release already
does. Most of it is a call into the region's `free`, which gives memory back only when it was
the last allocation, so the cost is small. It grows with a container of owning elements,
which waits for T-0145 anyway.

**Where the code is.**

| Piece | Where |
|---|---|
| The rules: `skipped_drops`, `built_in_region`, `replaced`, `whole_functions`, `returns_whole` | `dz_flow/src/release.rs` |
| A value lent as `&mut`: `Drops::keeps_lent`, `use_keeps`, `lent_by`, `lent_to`, called from `replacing` | `dz_flow/src/release.rs` |
| A trait method's value: `Drops::builds_whole`, `only_implementation`, `implementations`, called from `Whole::value` | `dz_flow/src/release.rs` |
| A generic body: `per_instance` in `skipped_drops`, `instance_skips_drop`; `BodyPlacement::skips_drop_per_instance`, `Site::per_instance` | `dz_flow/src/release.rs`, `dz_flow/src/placement.rs` |
| Where the instance's code decides: `Emitter::skips_drop` | `dz_cpp/src/lib.rs` |
| An inherited default's copy, made with the implementation's owner: `impl_default` | `dz_mono/src/lib.rs` |
| `format!`'s text, the site its macro's value is: `format_text` (the inverse of `formatted_by`) | `dz_flow/src/placement.rs` |
| The tests that pin what is kept today | `a_drop_is_skipped_only_when_its_region_frees_everything` and `a_drop_is_skipped_through_calls_traits_and_generic_bodies` in `dz_flow/tests/placement.rs`; `tests/run/region_skipped_drops`, and `a_generic_body_skips_a_drop_per_instance` in `dz/tests/run.rs` |
| The `format!` row's tests | `format_text_is_built_whole_where_it_is_placed` there; `create_strings` in `tests/run/regions` |

**The `format!` row, done 2026-11-14** (the user's choice, 2026-11-13). This kept its drop
only because of `format!`; with `String("…")` in the loop it was skipped, since T-0208 and
T-0209 follow the indexing and the `&mut` in a `let`. It now skips its drop:

```dz
fn create_strings() -> String {
    let mut strings: List<String> = List<String>()
    for i in 0..1000 {
        strings.push(format!("String number {}", i))   // in the region since T-0149
    }
    let selected: &mut String = &mut strings[500]
    selected.push_str(" - modified!")
    strings[100].push_str(" - changed too")
    println!("{}", selected)
    strings.push(String("One more string"))
    return strings[500]                                  // a copy, on the heap
}
```

How: `built_in_region` accepted a `Call` or a struct literal as a site built whole, and
`format!` is a `Formatted` node. It now judges one by the site that builds its text, the
lowering's `String("")`, which only the macro's `Formatter` writes, through a private `^mut
String` it only appends to. `Contents::built_here` goes through `built_in_region`, so a
pushed `format!` counts too, and `whole_functions` looks through it the same way, so a
function that returns `format!(…)` builds whole.

**What it would take.** Compiler work only (`docs/log/`). Each row is independent.

**The `&mut`, trait method and generic body rows, done 2026-12-01** (`docs/log/m22-placement.md`).

- *Lent as `&mut`*: `replacing` follows `fill(&mut xs)` into the callee, for a value
  `Drops::releasable`, so no part of it is a container of owning values its methods could
  fill from elsewhere. `keeps_lent` reads every use of the `&mut` parameter: assigning an
  owning part of it, `construct`, `destroy`, `move_out` or `move` on one, or letting the
  reference go anywhere but a call that keeps it (a `let`, a `return`, a field) replaces it;
  a method on it, a read, and `&mut` of a part that owns nothing do not; handing it on, as
  itself or as `&mut` of an owning part, to a function or a non-`virtual` method is followed,
  a call to itself taken to keep it. The answer is kept per body and parameter. A function
  whose value is built in a local it lends is whole through the same rule.
- *A trait method*: `Whole::value` accepts a call to a trait's method when the body it runs
  builds whole: on a concrete receiver (or `T::f()` on a concrete type) that one
  implementation applies to, that one; otherwise, through a type parameter or a trait
  object, every implementation. A `virtual` method's call is never accepted.
- *A generic body*: `skipped_drops` asks of a local whose type has a parameter everything it
  asks of a concrete one but the type (a part whose type has a parameter is taken to own
  memory, so it was built whole or never replaced too), and marks it `per_instance`;
  `Emitter::skips_drop` decides it for the instance being emitted, whose copy of the body is
  concrete, by `instance_skips_drop`: the type is releasable, and nothing reaches inside it
  through a `&mut`. `dz placements` says "drop skipped in an instance whose drop only frees".
- *Found on the way*, a leak on `master`: a generic function returning `List<T>`, `fn one<T>(x:
  T) -> List<T> in x@home`, was whole, since `returns_whole` cannot see that `List<T>` holds
  values that own memory, so `let names = one(s)` with a `String` from the heap skipped its
  drop and leaked the string. A call that is not a constructor and returns a container of
  owning values is now never whole.
- *Also on `master`*, the old rule took a trait method's call as whole when the trait's
  `TraitDefaults` body was, which, kept only for default arguments, has no `return` and was
  whole vacuously. No call reads it now.

**What is left.**

- *A function value's*, `let make: fn(i32) -> List<i32> = counted; make(n)`. Its call is
  placed, since a function type passes the placement on, but which function it is is not
  known. It would skip when every function taken as a value (every `FnItem` and
  `MethodItem` in the program, through a trait's every implementation for a trait's) whose
  type could be this one (the same result type, or one with a parameter) builds whole, and
  nothing else can make a function value: an `extern fn` has no body, so it is not whole, and
  reflection would need checking.
- *A trait's default that an implementation inherits*. `dz_mono`'s `impl_default` copies the
  trait's `Method` body with the implementation's owner, `ImplMethod`, which has no
  placement, so the copy builds every value on the heap, its result too, whatever placement
  it is passed (`Cached::values` in `tests/run/region_skipped_drops` shows it). Such a call
  is not taken as whole. The fix is placement's: emit the copy with the trait body's
  placement (the same expression ids; check that no decision depended on `Self`), and then
  `Drops::implementation` can return the trait's `Method` body for an implementation without
  its own. That is a result placement gap, more than a drop, and belongs with T-0141.
