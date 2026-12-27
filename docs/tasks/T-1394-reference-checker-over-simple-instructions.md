---
id: T-1394
title: The reference checker over simple instructions
milestone: M22
status: open
kind: feature
area: flow
filed: 2026-12-27
---

The check itself, over the graphs that T-1390 makes of a body: what each reference may view after each
instruction, what ends that, and what a signature promises. Every rule is written once, for an
instruction, and not once for each construct. `dz check --steps <path>`, in no usage text, prints what
it says beside what `dz check` does; nothing else depends on it yet.

`python tools/steps_compare.py` runs both over every corpus. Two numbers count: the mistakes a program
is marked with that the new check accepts, which must be none, and the good programs that it refuses.

## Where the code is

| What | Where |
|---|---|
| the walk over a body, each instruction, a use, a write, an end | `crates/dz_flow/src/steps/ties.rs` |
| what a place is, how places are numbered | `steps/ties/place.rs` |
| the slots of a type: which places keep a view | `steps/ties/slots.rs` |
| the state: what each slot views, loads, stores, joins | `steps/ties/state.rs` |
| what an event ends of what a view is of | `steps/ties/ends.rs` |
| a signature, with the types of the call and as written | `steps/ties/callee.rs` |
| what a clause names, what a result may view | `steps/ties/clauses.rs` |
| a call: separation, `kills`, `sends`, results | `steps/ties/calls.rs` |
| the operations with no body in Dazzle | `steps/ties/builtins.rs` |
| a body held to its own `in`, `kills` and `sends` | `steps/ties/own.rs` |
| `dz check --steps` | `crates/dz/src/check_steps.rs` |
| the comparison | `tools/steps_compare.py` |
| programs that only this check tells right | `tests/steps`, read by `crates/dz_flow/tests/steps.rs` |

## The numbers

After r508. "Not counted" is a mark that is not this check's to find, or that stage 4 is for: guards of an `Rc`, threads, homes, code that does not check.

| Corpus | programs | mistakes marked | of them accepted | good programs | of them refused | not counted |
|---|---|---|---|---|---|---|
| holes | 8 | 8 | 0 | 0 | 0 |  |
| flow | 105 | 504 | 0 | 11 | 0 | guards 9, homes 7, later 16, not checked 50, others 6, safe 3 |
| run | 414 | 0 | 0 | 414 | 3 |  |
| bench | 19 | 0 | 0 | 19 | 1 |  |
| examples | 13 | 0 | 0 | 13 | 1 |  |
| typed | 1 | 0 | 0 | 1 | 1 |  |
| errors | 700 | 482 | 0 | 33 | 0 | followed 1, also refused elsewhere 5, guards 83, homes 4, later 33, not checked 818, others 25, safe 9 |
| walks | 60 | 2520 | 0 | 40 | 0 | guards 108, safe 360 |
| views | 1919 | 1902 | 0 | 17 | 0 | followed 63 |
| audit | 916 | 610 | 0 | 212 | 0 | elsewhere 6, followed 4, guards 16, homes 4, not checked 105, others 22, safe 7 |
| nest | 552 | 474 | 0 | 78 | 0 | good, and refused before 6 |
| ties | 24 | 329 | 0 | 0 | 0 | guards 67 |
| matrix | 1966 | 1876 | 0 | 17 | 0 | followed 72, also refused elsewhere 30, not checked 77 |
| closures | 107 | 2497 | 0 | 39 | 0 | also refused elsewhere 34, guards 965, others 44 |
| held | 6336 | 3156 | 0 | 3156 | 0 | good, and refused before 1320, good, and refused by both 12, not checked 24 |

Over `examples/roguelike`, 2199 bodies: 0.50 s, built with `opt-level = 1` and nothing made faster yet. The whole of `dz check` there is 1.3 s, optimised.

## Good programs still refused

| What | Why | What it needs |
|---|---|---|
| `run/default_bodies` `grown_twice`, `run/self_members` `Flip::twice` | `Self` may be a view struct with a `drop` (T-1404) | the user's word on T-1404, or the default's body checked for each type |
| `run/view_struct_ties`, `Editor::begin` | `in (a, b)` does not say which `&mut` is of which (T-1407) | a clause for each tie |
| `std`'s `Split::init` | its constructor calls a `&mut self` method, which might swap its ties (T-1406) | a method that does so has to say it |
| `std`'s `Iterable::map`, `filter`, `Text::split` | they say `in (self, f)` and give what is in `self@*` | the clause corrected: the caller believes less than is so |
| `std`'s three arenas' `alloc` | a raw pointer with no `in` (`DZ0439`) | the clause |
| `bench/generics` `TreeMap::add` | writes over a value that owns, and says only `kills self@items` | the clause: a true mistake |
| `examples/ownership` `Shelf::grow`, `typed` `Owner::from` | they free what a reference views, and say no `kills` | T-1411, T-1409: true mistakes |
| 12 of `held`, `good_tup_opt_*_each` | `in self.f` of a tuple with a number of its own: by the signature the result may be in the copy that `or` makes | nothing: today's check refuses them too |

## Where it is stricter than the spec

A cast and what C gives are untied (§5.2), and "checked by nobody" (§6.7). This check follows a pointer through both, so it refuses `strchr`'s pointer read after the text was written over, which
is allowed and reads freed memory, in `unsafe`. No good program of the corpora is refused for it. The user decides which it is to be; until then it is no hole of today's check.

## The programs judged safe, run

Each entry of `SAFE` in `tools/steps_compare.py`, run under AddressSanitizer, with and without the region stack. "Clean" is a run that started, printed what is said, and ended with 0.

| Program | How it ended |
|---|---|
| `b4_a13` | clean, `0 1 2 3` |
| `b26_a4` | clean, `1` |
| `b40_a7`, `b40_a21`, `b40_a23` | clean, `0`, `0`, `1`. The last had not been run when it was first called safe |
| `guard_handed_on` `by_a_value` | clean, `unlocked 2` |
| `list_kept_in_a_view_struct_changed` `its_own_element` | clean, `0` |
| `reference_to_a_view_handed_on` | clean, `6 5 5 5 9 8` |
| `loop_kills_its_container` `rehash_while_walking` | clean, `400` |
| `result_in_two_homes` | clean, `1 2`, first run only for this table |
| `tuple_of_static_views_taken_apart` `through_a_pointer` | clean, with a caller whose texts are on the heap; first run only for this table |
| `container_by_hand_clauses_cut_short` `Names::pop` | **the first run failed**, access violation, and was reported as judged by reading, which it was not. The memory was the program's mistake: it frees with C what the region gave. With `malloc`, and `push` saying `kills self@items`, it is clean, `ab 8 a name…`, and a caller that keeps a text across `pop` is refused |
| `b38_a10` | **heap-use-after-free.** The compiler refuses the program for the element moved out of a list (`DZ0402`); the run was of one made by letting that error through. It was reported only as not makeable |
| the 54 `cursor_*` walks | 21 clean; 33 stop with `index 0 is out of bounds`, a panic and no freed memory read; run without the region stack only |

## What stage 4 needs

- the guards of an `Rc` and a `Weak`: what replaces a handle, over the whole program (T-1365)
- what a closure keeps, statics, and threads (`DZ0424`, `DZ0430` and on)
- the messages: what each finding says to a user, with its two places
- its time: each body's fixpoint clones whole states
