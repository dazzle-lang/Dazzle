---
id: T-0997
title: A value a function keeps where no clause can say was built in its caller's region
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-24
---

Found by `tools/fuzz_mix.py`, seed 21114, 2026-12-24. Safe code that reads freed memory:

```dz
static SHELF: Mutex<List<Loud>> = Mutex<List<Loud>>(List<Loud>())

fn put_or_back(n: i32, p: Loud) -> Loud in p@home {
    if n > 0 {
        shelve(p)       // into SHELF
        return mk(90)
    }
    return p
}
```

A caller builds what it hands over by what the signature says: `in p@home` says the result may be where `p`
is, so `p` was built where the result goes, a block's region. The body also puts `p` in a static behind a
lock, and the region ended first. No clause can say that: `sends` goes to a parameter or a plain static.
The same for what a function is lent, `kills xs`, and takes out of it: a list popped into a channel, an
optional taken into a thread, a value put in an `Rc`. It is as old as placement by clauses (D-0097).

**Fixed** with a summary, as the parameters that stay in a call have one (T-0142): for each function of the
program's, the inputs whose memory may leave for somewhere no clause names (`Staying::left`). It is worked
out by the walk that checks `sends` and `in x@home`, module by module, to a fixpoint. A caller's region is
refused for what it hands such an input, by value or lent, so it is built on the heap.

- **What leaves**: what goes by value to a parameter that neither stays in its call nor is in a clause; into
  an `Rc`; through a guard, or an `Rc` an input holds; to a static; and what goes to an input that itself
  leaves in the callee.
- **A call that names no one body**, through a trait, a base or a function value, does what any body it may
  run does. That is a fact of the whole program (`Dispatched`), so it is one of the answers a rebuild that
  places only some modules compares (`release::shared_answers`): a change to it places every body again.
- **Code that runs with no call written**, a `drop` or a method of a trait of `std`'s, that lets part of its
  value leave: a body with a value of such a type places nothing in a region.
- `std`'s functions are taken at their clauses, as everywhere (A1 in `docs/soundness-ties.md`). One handed a
  function that lets its arguments leave is not.

No program is refused for it, and none changes what it does. What the language says is in spec §6.7.

Tests: `tests/run/kept_out_of_sight`, a road out to a case, each of which crashed or read another value's text.

**Measured** (Windows, clang, `--release`, `tools/bench_ab.py`, d6e2be46 against this). All sixteen programs
have the same C from both, so their time, peak and faults, which `tests/bench_programs/pins/` holds, are what
they were. Of the 339 programs in `examples`, `tests/run` and `tests/bench_programs`, one places anything
else: the roguelike's `read_bestiary`, whose `out.add(…)` puts the text it is given in an `Rc`, so two strings
of each creature, read once at the start, went from the caller's region to the heap. That is the bug's own
shape. Its game of 1,500 turns took 3.28 s and 5.95 MiB before
and 3.06 s and 6.02 MiB after, 1,706 page faults and 1,711, medians of 5.
Not measured on Linux or macOS, where the C is the same too.

Working it out took 26% of `dz placements` on the roguelike, the biggest program here, at first, and takes
5% now: callees are read before their callers, and a body again only when a summary it reads has changed,
which the claims of T-0142 are read by too.

## Where the code is

| What | Where |
|---|---|
| The summary, and what a call that names no body may do | `crates/dz_flow/src/placement.rs`, `Staying::left`, `Dispatched`, `staying_params` |
| What leaves a body | `crates/dz_flow/src/ties/body.rs`, `analyse_leaving`, `homes_left_by`, `homes_give`, `homes_give_viewed` |
| A caller's region refused | `crates/dz_flow/src/ties/body.rs`, `call_inner`, `leaves_in_call` |
| The small programs it was found with | `tests/run/kept_out_of_sight` |
