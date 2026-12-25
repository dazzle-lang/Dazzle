---
id: T-1160
title: A generic body builds and drops a value the main thread owns on another thread
milestone: M19
status: done
kind: bug
area: threads
filed: 2026-12-24
---

A generic body is checked once, where `T`'s `drop` is not known. `fn churn<T>() { let x: T }` says nothing of the
main thread, and `spawn(churn<D>)`, with a `D` whose `drop` is `#[main_thread]`, dropped one on another thread: two of
them at once lose counts in a plain static. So did a call in a `parallel` block or a pass, `List<T>::resize`, a generic
struct's method, `K::Made` of a trait, a trait's method given by a generic `impl`, a `clone`, a `drop`, a `format`, an
operator and an override. Found by the threads audit (CT-06).

## Where the code is

| What | Where |
|---|---|
| the rule asked of the instances | `crates/dz_mono/src/main_thread.rs`; its first lines say how it reasons |
| the bodies as they are run, with who calls whom | `crates/dz_mono/src/graph.rs`, `Graph::of` |
| what a statement builds at its default | `Built` and `Defaults` in `crates/dz_flow/src/implicit.rs` |
| where an instance was first asked for | `Mono`'s `at`, `enqueue` in `crates/dz_mono/src/lib.rs` |
| the quick look before it, for `dz check` and the editor | `may_be_chosen` there |
| when it is asked | `crates/dz_driver/src/lib.rs`, after the instances are made |
| a function marked for what only its instance does | `may_be_built_on_main_thread`, `crates/dz_check/src/check/main_thread.rs` |

**Done** (2026-12-25).

- **What an instance can do that its template could not say is one thing**: build a value of a type the caller chose, at
  its default. Any other value of the type came from code the checker held, and none crosses, so whoever has one is on the
  main thread. So the pass looks for the instances that build one, a `Font` whose no-argument constructor is
  `#[main_thread]` as much as a `Window` whose `drop` is.
- **The error is at the code that chose the type**, `spawn(churn<D>)`, and says what is built, whose `drop`, and where. It is
  the code the rule already has: `DZ0594` for a function value, `DZ0598` in parallel code, `DZ0592` for a caller that does
  not say `#[main_thread]`, `DZ0595` for what an `impl`, an `override`, a `clone` or a `drop` gives.
- **A generic function of the program's that calls another is not where the type is chosen**, nor is `std`: it is said once,
  where the type is written.
- **`#[main_thread] fn helper() { churn<D>() }` was refused**, `DZ0593`, "does not need it". A function that chooses such a
  type for a generic may say it, and has to. A function whose generic builds none at that type may say it too: whether it
  does is not known where `DZ0593` is asked, and an attribute too many is safe.
- **A trait's method given by a generic `impl` is `DZ0595` only at a type that needs it**, where the value of the type is
  made, since a call through the trait may run anywhere.

**The rest of the class**, each looked at for a rule asked of a body once that depends on what `T` is:

- `Send` and `Share` are bounds, asked where the type is chosen; a `T` with none crosses nowhere. A closure made in a
  generic body is held by the types of what it captures, a `T` among them.
- A trait's method through a `T: Trait` bound is held to the trait's own declaration, which an `impl` may not exceed.
- `#[no_heap]` takes a type parameter for one that allocates, so the probes were refused, some that need not be (T-1170).
- A `T` that is a view, or that has `kills`, is held by its bounds and by the ties of the call that gives it (§6.7).
- A generic behind a trait object is not built yet (`DZ0801`).
- `Rc`'s counts are atomic wherever a generic body gives a type parameter to parallel code (§22.4).

**What it costs.** Nothing in a program with no type that has such a `drop` or constructor. A build has its instances already, and asks only
whether one builds such a type, which most say no to. `dz check` and the editor do not write instances out, so they look first at
whether the program gives a generic such a type anywhere (`may_be_chosen`): the 656 lines of the audit's `manager`, with a type
added that has one, check in 136 ms as before. Only where a program does are they written out to be asked: `roguelike`, 1267 lines
over raylib, spends 207 ms of its 1.1 s on instances, where it spent 70 (medians of seven, on a busy machine).

Tried, each refused as it should be, or run where it is right: `churn<D>` through `spawn`, a `parallel` block, a pass, a
function value in a local, in a field and in an array; through one more generic function; through a generic struct's method,
static method and method taken as a value; a type inside, `(D, i32)`, `[2]D`, `List<D>::resize`; `D? = none`, which builds
none; an associated type; a `K` whose `impl` chooses the type; a trait's static method and its default body; a generic
`impl` of `Clone`, `Drop`, `Format`, `Add`, `Iterate` and `Default`; a union whose first variant holds a `T`; the default of
a field and of a parameter; a `PhantomData`-like struct that holds none and builds one in its `drop`; `Once<D>`'s value; a
variadic function; a closure in a generic body, given to another thread and not.

Tests: `tests/errors/{main_thread_in_an_instance,main_thread_in_an_instance_unmarked}`,
`tests/run/instances_on_the_main_thread`.
