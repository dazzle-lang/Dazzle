---
id: T-0929
title: A closure called in a parallel block is not checked as one given to a call
milestone: M19
status: done
kind: bug
area: concurrency
filed: 2026-12-23
---

Found 2026-12-23 while testing T-0897. §22.7 says a `view fn` parameter given to code that runs at
once is taken to write everything it views. These passed, and raced:

```dz
fn twice(f: view fn()) {
    parallel {
        f()
        f()
    }
}

fn main() {
    let mut n = 0
    twice(fn() { n += 1 })
}
```

The same with `run(f)` twice, and `f()` beside `r()` for two closures of one body. A closure the
block calls was not looked at, only its arguments; and one given to a call was asked whether it is a
view before whether it is a closure, so it only read.

Now the function value a call runs is given to it as an argument is, its type must be `Send`, and a
closure of unknown captures writes what it views. So a function that calls its `view fn` parameter
in a `parallel` block says `lends` for it. r346. Tests: `tests/errors/parallel_closure_called.dz`,
and what is allowed in `tests/run/parallel`.

## Where the code is

| What | Where |
|---|---|
| what a `parallel` call is given | `record_parallel`, `crates/dz_flow/src/ties/body.rs` |
| what may cross to a thread | `parallel_crossings`, `crates/dz_check/src/check/parallel.rs` |
