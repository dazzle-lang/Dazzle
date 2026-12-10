---
id: T-0544
title: "A handle cloned from an Rc lent as & writes its value unseen: a data race and a use after free in safe code"
milestone: M19
status: done
kind: bug
area: threads
---

**Done 2026-12-10** (D-0162, r253): worked out over the whole program, the user's choice;
see "What was done" at the end. **High importance: memory unsafety with no `unsafe`.** Found
on 2026-12-10, probing the user's question of how safe nested `parallel` code is.

## What is wrong

§14.5 (T-0527) and §22.4 both take a call given an `Rc<T>` only through `&` to read its
value and never write it. That is false: `clone()` on a `&Rc<T>` gives an owned handle, and
`if let &mut` on that writes the value every other handle shares.

**On one thread: a use after free.** T-0527's own program, with `rename` given `&Rc<Unit>`
and cloning it, is accepted and prints garbage (`DZ_REGIONS=0`, Linux):

```dz
fn rename(other: &Rc<Unit>) {
    let mut mine = other.clone()
    if let &mut m = mine {
        m.name = String("z")            // frees the text `text` views
    }
}

fn main() {
    let rc = Rc<Unit>(Unit{ name: String("a long enough name to live on the heap, not inline at all"), hits: 0 })
    if let &n = rc {
        let text = n.name.as_str()
        rename(&rc)                     // should end `text`: DZ0413
        println!("{}", text)
    }
}
```

**Across threads: a data race, and a corrupted heap.** Each is accepted with no `unsafe`:

| Program | Result |
|---|---|
| `parallel { bump(&rc, 1e6); bump(&rc, 1e6) }`, `bump` cloning and adding 1 to a field | 1,953,647, not 2,000,000 |
| `parallel for _i in 0..16 { bump(&rc, 1e5) }` | 841,136, not 1,600,000 |
| the same clone and write inline in the pass, no call | accepted |
| four calls given `&Rc<Bag>`, each pushing to `bag.items` through a clone | glibc `realloc(): invalid old size`, 3 runs of 4 |

The counts are atomic in all of these (D-0154 sees the handle reached), so the handles stay
sound; the value is what races.

**A second route to the same write: a worker's `#[thread_local]`.** A thread-local static
needs no `#[main_thread]` (§22.5), and an `Rc<T>` may cross as a `parallel` call's result
(§22.4). So a worker can keep a clone in its thread-local and return another, and a later
block writes the value from two threads: one call through the handle it is given, the other
through its static, reached by name, which DZ0424 cannot see. Measured: 2,099,765 and
similar, where only whole multiples of 100,000 above 2,000,000 are possible.

```dz
#[thread_local]
static KEPT: Rc<Counter> = null

fn keep_one() -> Rc<Counter> {          // run as a block's call, on a worker
    if KEPT != null {
        return KEPT.clone()
    }
    let fresh = Rc<Counter>(Counter{})
    KEPT = fresh.clone()
    return fresh
}

fn bump_kept(n: i64) {                  // writes through the worker's KEPT
    for _i in 0..n {
        let mut extra = KEPT.clone()
        if let &mut v = extra {
            v.value += 1
        }
    }
}
// main: `mine` from `parallel { idle(); let r = keep_one() }`, then, in a loop,
// parallel { bump_given(&mine, 100000); bump_kept(100000) }
```

The programs are in the session's scratchpad only; the fix adds them as tests.

## What a fix has to do

A call or a pass may write an `Rc<T>`'s value when it, or anything it calls, writes through
**any** handle of a `T` whose value may be the same (`handles_meet`), however it got that
handle: given `&mut` or by value, cloned from a `&`, read from a `#[thread_local]`, or
built from a `Weak`. Then:

- the parallel check takes such a call as writing the shared place `Rc<T>[*]`, so it meets
  every other call that reaches an `Rc<T>` (DZ0424), and a pass doing it is DZ0430, as a pass
  writing anything from outside is;
- the single-thread check (T-0527's `rc_values_written`) takes such a call as ending the
  caller's views into that value (DZ0413);
- `#[thread_local]` needs nothing more: once the write is seen, `bump_kept` beside
  `bump_given` is two calls writing `Rc<Counter>[*]`.

Calls that only read through `Rc`s, §22.4's `draw(&sprites)` beside `draw_ui(&panels)`, stay
accepted: what decides is whether the callee writes, not how it was given the handle.

## The question for the user

How a caller knows the callee writes, which decides whether the language changes:

1. **Worked out over the whole program, nothing written.** Each function's "writes through
   an `Rc<T>`" is found from its body and its callees, as D-0154 finds which counts are
   atomic; a call through a function value takes the widest of the functions that fit its
   type and are made into values, and a `view fn` whose captures are not known, every `Rc`
   type (as T-0527 does now). No new syntax; §14.5's and §22.4's "through `&` only reads"
   become "a call that writes through any `Rc<T>`". Cost: a function's acceptance depends on
   bodies it does not see in its signature, as atomic counts already do; a library change
   can refuse a caller.
2. **Said in the signature, held to the body,** as `kills`, `lends` and `#[main_thread]` are:
   a clause naming the `Rc` types a function writes through, written by `dz fix`, carried by
   function types. Local reasoning, more to write. The clause's spelling is the user's.

Either is a §21 row and revises the parts of D-0094 (point 2) and D-0154 that say `&` reads.

## Where the code is

| What | Where |
|---|---|
| A call that may write an `Rc`'s value, single thread (T-0527) | `rc_values_written`, `crates/dz_flow/src/ties/body.rs` (~1762), called from `call` (~1728) |
| What a parallel call reaches through `Rc`s, and whether it writes | `handles(table, ty, write, at)`, `crates/dz_flow/src/ties/body.rs` (~223), used by `record_parallel` |
| The parallel conflict, DZ0424; a pass writing outside, DZ0430 | `crates/dz_flow/src/ties/report.rs` |
| `#[thread_local]` needing no `#[main_thread]` | `note_static`, `crates/dz_check/src/check.rs` (~2872) |
| Which counts are atomic, whole program (a model for option 1) | D-0154; `crates/dz_check/src/threads.rs` |
| The rules | spec §14.5 ("Any two `Rc<T>`s may hold one value"), §22.4, §22.5 |
| The summary, worked out over the whole program | `crates/dz_flow/src/rc_writes.rs` (`RcWrites::of`, `guard_writes`) |
| Where it is read: views, `parallel` calls, passes | `call_writes`, `rc_values_written`, `record_parallel`, `pass_writes_handle`, `crates/dz_flow/src/ties/body.rs` |
| Its fingerprint in the body cache's key | `check_files_cached`, `crates/dz_flow/src/lib.rs` |
| The tests | `tests/flow/rc_written_unseen.dz` |

## What was done (2026-12-10)

The first answer, the user's choice (D-0162, r253). `rc_writes.rs` finds each function's
writes through `Rc`s from its body (a `Guarded` node on an `Rc` whose target is writable and
not read as a copy or `&`) and, to a fixpoint, from what it calls, drops and is given to call.
A call then ends views into the value (DZ0413), writes the shared place in a `parallel` block
(DZ0424), and is refused in a `parallel for`'s pass, as a guard written through there is
(DZ0430). Every program above is in `tests/flow/rc_written_unseen.dz`, refused, beside reads
side by side and a writing call beside one that reaches no `Rc`, accepted.
