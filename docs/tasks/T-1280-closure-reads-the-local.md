---
id: T-1280
title: A closure over a text or a slice read the one the local held when the closure was made
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

```dz
let mut word = "a"
let f: view fn() -> usize = fn() { return word.byte_len }
word = "bcd"
f()                             // 1, and 3 when the closure is made in an inner block of a loop
```

§7.8 says that a local the body reads is captured as `&` and that nothing is copied, so `f()` is 3. C holds a `&` of a
text or a slice as the text or the slice, so the captures' array had the address of a copy (T-0450), made where the
closure was: again on each pass of a loop, in one place since T-1214. Every other local that can be given another value
was captured by its address already, and so was one the closure writes. A `&T` local cannot be given another (§5.2).

**Done** (2026-12-25): the array has the address of the local, which each use reads through, so a write by another
closure, called in between, is seen too. A local that is not `mut` is still copied, which nobody can tell apart. What
the local is given has to live as long as the closure is used (T-1219).

## Where the code is

| What | Where |
|---|---|
| The captures' array | `crates/dz_c/src/lower/coerce.rs`, `closure`, `captured_place` |
| The closure's side, a capture's name | `crates/dz_c/src/lower.rs`, the parameters under `body.captures` |
| Test | `tests/run/closure_reads_the_local` |
