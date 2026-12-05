---
id: T-0278
title: Rc counts atomic per type or per field, not for the whole program
milestone: M19
status: open
kind: design
area: concurrency
---

**Asked by the user on 2026-11-27**, after T-0266 made `Rc` and `Weak` counts atomic in any
program with a `parallel` block, a `parallel for` or `spawn`. Then every `Rc` in such a
program pays an atomic increment, about 20 cycles where a plain one is 1, and the C
compiler can no longer cancel the count up and down every `or` and `if let` does, even for
an `Rc` only ever used on one thread. The user asked for it to be decided per usage, not for
the whole program. Not decided yet; the two options discussed:

1. **Per type.** A compile-time constant per type, a builtin such as `concurrent(T)`, true when
   a `parallel` block or loop reaches a value of `T`, which `std`'s code (or `unsafe` code)
   reads to choose atomics: `if concurrent(Rc<T>) { … } else { … }`, the branch not taken never
   generated. General, not special to `Rc`. An `Rc<Texture>` that reaches parallel code
   somewhere is atomic everywhere, `Rc<Button>` and `Rc<UiElement>` alike (they share a count),
   and `Weak<T>` with `Rc<T>`. The spelling is the user's.
2. **Per field and per local**, the user's own idea (`Rc` and an atomic `Arc` underneath,
   chosen by the compiler). Sound, since a plain count is only touched while no block or loop
   runs: `Sprite.texture` atomic because sprites reach parallel code, `Cache.textures` and a
   local never given to it plain, converting at assignment. A field belongs to its struct,
   so it is atomic for every value of it; a container is two instances; a function given
   both kinds is compiled twice. Much more work, and invisible in the language.

Per call site is not possible: a handle's drop is one generated C function per type (the
C++ output's destructor before T-0342), so the same `Rc<Texture>` cannot count plainly in
one function and atomically in another without two C types or a check at run time. `spawn` needs neither, since it takes no `Rc`.

The recommendation was per type first, per field built on it once a benchmark shows what it
saves. A spec change to §22.4 either way.

## Proposed (2026-11-28), for the user to decide

**Do T-0002 first, then measure, then this.** (T-0002 is done, 2026-11-28.) Most count
traffic in a game is not `Rc`s being made or dropped but the guard each `or` and `if let`
takes on a handle, one increment and one decrement every time, which is exactly what turns
atomic. T-0002 removes the guard wherever nothing in the body can replace the handle, which
is nearly every draw loop. What is
left to make plain after that is the counts of `Rc`s actually created and dropped, and a
benchmark (`dz bench`, a draw loop of `Rc<Texture>` sprites in a program that also has a
`parallel for`) shows whether it is still worth a language feature.

**If it is, per type, spelled as an intrinsic of `std` rather than a builtin for everyone.**

- **What the compiler works out.** After monomorphization (it sees the whole program, §8.4),
  the set of value types whose count another thread may touch: every `T` such that a
  `parallel` block's call or a `parallel for` pass reaches an `Rc<U>` or `Weak<U>` whose count
  is `T`'s (`handles_reached`, already used to check §22.4). A count is shared along upcasts,
  `Rc<Button>` with `Rc<UiElement>`, so the set is closed under `handles_meet`: one count
  class atomic means every type in it is. Anything the walk cannot follow, a trait object
  that may hold one, say, makes the class atomic; when unsure, atomic.
- **How `std` reads it.** `RcBlock<T>`'s four count functions take the answer as a
  compile-time constant, `#[intrinsic] fn counted_across_threads<T>() -> bool`, and branch on
  it; the branch is folded when the generic is instantiated (spec §8.3), so the branch not taken is never emitted.
  It replaces the `DZ_PARALLEL` macro and its whole-program switch (`runs_in_parallel`).
- **Why an intrinsic, not `concurrent(T)` for all code.** The answer depends on the whole
  program, so a library that branched on it would compile differently in each program that
  uses it, and its behaviour, not only its speed, could change with code far away. `std`'s
  counts only change speed. Users who write their own counted type write it on `Rc`, or ask
  for the builtin when a case needs it.
- **What it costs.** The fingerprint `dz build` reuses (`Facts::of` in `reuse.rs`) hashes the
  set instead of one bool, so adding a `parallel for` that reaches `Rc<Texture>` rebuilds
  what counts `Texture`s, not everything. The LSP is unaffected: it does not generate code.
- **The spec.** §22.4's "atomic in a program that runs anything in parallel" becomes "atomic
  for a type whose count code running at the same time can reach", a §21 row, since it
  changes what a program promises about cost, though nothing about what it does.

Per field (option 2) stays out until a benchmark shows that one type being atomic
everywhere costs a real program something per type cannot fix.

## Where the code is

| Piece | Location |
|---|---|
| The whole-program switch | `runs_in_parallel` in `crates/dz_check/src/threads.rs`; `parallel` in `crates/dz_c/src/lib.rs`; `DZ_PARALLEL` in `crates/dz_c/src/runtime.rs`, set by `crates/dz_c/src/pieces.rs`; the fingerprint in `Facts::of` (`crates/dz/src/reuse.rs`) |
| The counts | `crates/dz_project/src/std/memory/rc_block.dz` (`rc_count_*`), `rc.dz`, `weak.dz` |
| What reaches parallel code, by type | `handles_reached` in `crates/dz_check/src/threads.rs`; `record_parallel` in `crates/dz_flow/src/ties/body.rs` |
