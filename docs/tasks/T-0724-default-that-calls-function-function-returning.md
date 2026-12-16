---
id: T-0724
title: A default that calls a function, of a function returning a String, is called without its placement
milestone: none
status: done
kind: bug
area: codegen
---

**Found 2026-12-16**, testing named arguments (T-0068), and on `master` before them:

```dz
fn noted(w: i32) -> i32 { return w }

fn rect(x: i32, w: i32 = noted(10)) -> String {
    return format!("{} {}", x, w)
}

rect(1)
```

was C that did not compile: `too few arguments to function 'rect__default1'`. A default
that is not a literal is emitted as a function of its own, whose body is a copy of the
function's (`default_body`), so it has the function's owner, and with it the hidden result
placement the function takes when its result is placed, as a `String`'s is (spec §14.6).
Its prototype took `dz_result`, and every call of it passed nothing. A C error in generated
code, so a compiler bug (invariant 7).

**Fixed**: `default_arg` passes the heap's placement when the function takes one, as every
call the compiler writes itself does where nothing placed the value
(`heap_placement_text`): a default's value is an argument, and nothing placed it. The same
call serves a default left out at the end, one left out between arguments passed by name,
and a constructor's defaults. Held by `tests/run/defaults` (`labelled`).

## Where the code is

| What | Where |
|---|---|
| A default's value, and its function's call | `crates/dz_c/src/lower.rs`, `default_arg` |
| The default's body | `crates/dz_c/src/lower.rs`, `default_body` |
| Which functions take a result placement | `crates/dz_c/src/lib.rs`, `takes_result` |
| Test | `tests/run/defaults/src/main.dz`, `labelled` |
