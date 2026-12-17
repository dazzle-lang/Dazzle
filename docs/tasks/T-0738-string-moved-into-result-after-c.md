---
id: T-0738
title: A String moved into the result after a C call read it is DZ0421, returns what it owns
milestone: M22
status: dropped
kind: bug
area: ownership
---

Found 2026-12-16 while looking for T-0733: a game's `make(vs: String, fs: String) -> Game`,
building its shader with raylib and keeping the shader's source paths, is refused.

```dz
struct Game {
    pub n: i32 = 0
    pub vs: String
}

#[main_thread]
fn make(vs: String) -> Game {
    return Game{ n: mini::mini_length(vs), vs: vs }   // DZ0421
}
```

```
error[DZ0421]: `make` returns what `vs` owns, and its result does not say it lives there
  = help: a caller keeps the result where its signature says it lives: write `in vs@home`
    after the result's type (D-0097)
```

With `n: vs.len() as i32` in place of the C call, it checks clean, and so does `vs:
vs.clone()`. With `mini::mini_length(vs.as_cstr())` it is still refused, so it is the C call
reading `vs`, not `String`'s conversion to `&cstr`. A by-value `String` moved whole into the
result is the result's own (D-0097: a by-value parameter's home is the caller's, and moving
it into what is returned is what `make` is for), and a C call that only read it before does
not change where it lives. Valid code refused: a bug.

Reproduce with `tests/run/cinterop`'s `mini` library (copy its `dazzle.toml` and `vendor/`).

## Dropped (2026-12-17): not a bug, the rule of D-0097

Filed from a wrong reading: the `vs.len()` variant was refused too, its `DZ0421` cut off the
output looked at. Every variant is refused alike, a C call or not (`len`, `&vs` to a
function of the program's own, `vs.as_str()`, a C call taking no text), and rightly: a
parameter taken by value and returned, here inside the `Game` it is moved into, is in its
own home, the caller's, and the result says so with `in`, as §6.7 and r119 have it (`fn
largest<T: Ord>(a: T, b: T) -> T in (a@home, b@home)`). The help names the clause and `dz
fix` writes it: `fn make(vs: String) -> Game in vs@home` checks, builds and runs. `vs:
vs.clone()` passes because the clone is new memory the result's placement builds.

## Where the code is

| What | Where |
|---|---|
| `DZ0421`, a result in a parameter's home | `crates/dz_flow/src/ties/body.rs`, the homes analysis (`homes_call`, `homes_give`, `Homes::returned`), reported in `crates/dz_flow/src/ties/report.rs` |
| What a C call does to what it is given | `crates/dz_flow/src/ties/body.rs`, `homes_call` and `call_inner` (a C function's signature has no clauses) |
