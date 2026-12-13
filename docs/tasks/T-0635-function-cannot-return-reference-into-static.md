---
id: T-0635
title: A function cannot return a reference into a static Once with `in STATIC`
milestone: none
status: open
kind: bug
area: flow
---

Found growing the roguelike (T-0138, 2026-12-13). A function that hands out what a static
`Once<T>` holds, the way a game names its data tables once, is refused, and the message
contradicts itself: the reference points into `TABLE`, and the signature says `in TABLE`.

```dazzle
static TABLE: Once<List<i32>> = Once<List<i32>>(build)

fn build() -> List<i32> {
    let mut xs = List<i32>()
    xs.push(4)
    return xs
}

fn table() -> &List<i32> in TABLE {
    return TABLE.get()   // DZ0414: this points into `TABLE`, and the signature says `in TABLE`
}

fn main() {
    println!("{}", table()[0])
}
```

`Once::get` is `-> &T in self` (`std/sync/once.dz`), so the reference is in the static
itself; either the comparison of the returned tie with the signature's `in` treats a static
receiver's tie as something other than the static's name, or the two are compared as
strings that differ in a way the message does not print. Either way, if `in STATIC` is not
what such a function may say, the message should say what it may.

The roguelike works around it by copying (`game_powers()` in
`examples/roguelike/game/src/powers.dz` returns `POWERS.get().clone()`), which costs a copy
of every formula per world.

## Where the code is

| What | Where |
|---|---|
| The message | `crates/dz_flow/src/ties/report.rs`, the `else` arm near "and the signature says" |
| `Once::get`'s signature | `crates/dz_project/src/std/sync/once.dz` |
