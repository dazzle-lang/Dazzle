---
id: T-1619
title: Threads joined by channels are tested by random programs
milestone: none
status: done
kind: feature
area: std
filed: 2027-01-01
---

Channels had `tests/run/channels` alone, which is one order of events. No generated program had a channel whose ends go while other threads use it.

`tools/fuzz_channels.py` writes them. A case is two to six threads joined by channels, one of them the program's own. What goes through is an item by itself, in a
`Box`, an optional, a tuple, a list or a union, with the sender of its answer, in a receiver that still has items, or beside a clone of the sender of the same
channel. Senders are cloned, held in a struct, shared by a `parallel for` and given up at any moment; a receiver may stop after some items. Python works out what
holds in every order: items each thread received, their sum, requests answered, the order of each sender's items, nothing left alive.

**It finds what it is for.** `std/sync` broken on purpose, 4 programs each, all six caught:

| Broken | What it said |
|---|---|
| the last sender wakes nobody | never ended |
| a value sent wakes nobody | never ended |
| the last sender frees the channel while the receiver lives | wrong, or never ended |
| what is queued stays when the receiver goes | 20 left alive |
| the newest item first | order wrong |
| senders counted without the lock | never ended, 1 of 4 |

**What it found: nothing.** 30 programs of 12 cases, 10 runs each, by Cranelift with memory tracked, and 16 by clang, optimised (Windows).

CI runs seed 1 with memory checked, and seed 101 under ThreadSanitizer, which Windows does not have.

**Left.** A thread whose handle is dropped and never joined, `Once` and `Mutex` beside the channels, and a panic while a channel is in use.
