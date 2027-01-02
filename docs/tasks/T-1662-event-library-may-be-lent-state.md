---
id: T-1662
title: An event of a library may be lent the state to read, and run on any thread
milestone: none
status: done
kind: feature
area: language
filed: 2027-01-02
---

Agreed with the user on 2027-01-02, for a web server: `on http::request(app: &App, req: &http::Request) -> http::Response`, run by many threads over one state. The language refused it: every
event took `&mut T` and was `#[main_thread]` (`DZ0938`, `DZ0598`).

**What is done.**

- In `pub events<T: Share>` an event may be lent `&T`. It is a trait whose method has no `#[main_thread]`, so all else is what traits have: the library may call it in a `parallel for`, and a handler that needs the main thread is `DZ0595`, on the handler.
  Without `Share` in the block it is an error there. What is written out for the library, `T: events`, `on start<T>`, `on tick<T>` and a handler for any state, asks for `Share` by itself, and so does a library built on such a one.
- A state that is not `Share` was three `DZ0531`, one for each event. It is one, at the last field of the program's own on the way to what is not.
- `Program::should_return()`, by `dz_hot_calls_back` in the runtime. One thread at a time looks at the file `dz dev` writes, two hundred times a second at most, and the others read one atomic.

**A reload beside threads.** They are in the library's step, which new code waits for, so none is in old code or has a reference into the state when it is moved: a borrow of the state cannot leave the `parallel for`, and a thread of `spawn` may not
have one (§22.11). `threads_that_serve_come_back_for_new_code` changes the state's layout six times under four threads that read and write it.

| What | Where |
|---|---|
| the forms, the marks, `Share` | `shares`, `ask_of`, `declares`, `events_of` in `crates/dz_macro/src/events.rs` |
| the field that is not `Share` | `state_not_shared`, `crates/dz_check/src/check/events.rs` |
| a handler that needs the main thread | `FnSig::any_thread`; `settle_main_thread`, `crates/dz_check/src/check/main_thread.rs`, and at the types a generic is called with `not_in_event`, `crates/dz_mono/src/main_thread.rs` |
| `should_return` | `crates/dz_project/src/std/core/program.dz`; `dz_hot_calls_back`, `dz_hot_between` in `crates/dz_c/src/runtime/swap.c` |
| the tests | `crates/dz_driver/tests/events.rs`, `tests/run/library_events_shared`, `tests/dev/threads` |
