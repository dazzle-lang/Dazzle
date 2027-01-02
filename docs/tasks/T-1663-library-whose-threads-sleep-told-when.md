---
id: T-1663
title: A library whose threads sleep is told when to come back from a step
milestone: none
status: open
kind: feature
area: std
filed: 2027-01-02
---

`Program::should_return()` (T-1662) is for threads that are awake: each asks it as it goes round. A web server's threads sleep in the system's poll until a client sends something, and nothing wakes them when `dz dev` has new code. So the HTTP package has one of them
wake 20 times a second to ask, and only under `dz dev`, which it knows from `DZ_DEV`, a variable that is between `dz dev` and the run-time and not for libraries. `#if DEBUG` is no substitute: `dz dev --release` is no debug build.

**The choices.**

1. **A function the library gives, called when its threads are to come back.** Nothing of the library's asks, and its threads sleep with no limit.

   ```dz
   static WAKERS: Mutex<List<net::Waker>> = Mutex<List<net::Waker>>(List<net::Waker>())

   fn wake_all() {
       let mut held = WAKERS.lock()
       for &waker in held.get_mut() {
           waker.wake()
       }
   }

   on start<T>() !-> T {
       Program::wakes_with(wake_all)
       …
   }
   ```

   Under `dz dev` the run-time starts one thread at that call, which looks at what `dz dev` writes, 200 times a second as `should_return()` does, and calls the function once there is something. In any other program the call does nothing and there is no thread.
2. **A plain answer to "does `dz dev` run this?"**, `Program::is_reloadable()`, and the library wakes a thread now and then itself, as it does today. Least to build; the sleep's limit stays what a reload waits, and every such library writes it again.
3. **A call that waits**, `Program::wait_to_return(limit)`, for a thread the library keeps for it. It needs a limit, since the step may end for another reason and that thread with it, so it asks in the end as the second does, and costs a thread in programs that `dz dev` does not run.

**The pick: the first.** What was asked of it, whether it is safe over a swap:

- **The old code stays loaded.** `dz_hot_codes` keeps every version, and nothing is unloaded, so a function pointer into an old one can always be called. `dz_hot_fn_of` gives the newest version of it, so the new code's function is what runs, with nothing registered again.
- **It is never called while code is swapped.** The thread that looks holds `dz_hot_looking`, which the main thread takes before it puts code in: it holds it over the call too.
- **It may run on any thread**, and a `fn()` says so: one that touches a plain static or needs the main thread is refused where it is given (§22.5). So what it wakes is in a `Mutex` or an atomic.
- A closure that captured something is not a `fn()` and cannot be given.

To find out while it is built: that the function may be called a second time, for the next reload, and before the threads sleep: a waker that is woken while nobody sleeps has to be remembered, as `net::Waker` does; and a wake between a thread's `should_return()` and its sleep.

| What | Where |
|---|---|
| `Program` | `crates/dz_project/src/std/core/program.dz` |
| who looks, and when code goes in | `dz_hot_calls_back`, `dz_hot_between`, `dz_hot_fn_of` in `crates/dz_c/src/runtime/swap.c` |
| what a build without `dz dev` has | `crates/dz_c/src/runtime/program.c` |
| the test to extend | `threads_that_serve_come_back_for_new_code`, `crates/dz/tests/dev.rs`; `tests/dev/threads` |
