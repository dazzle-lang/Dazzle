---
id: T-0634
title: A virtual method of a base that owns no memory cannot say its result is in self@home
milestone: none
status: open
kind: bug
area: language
---

**Met on 2026-12-13** in the roguelike (T-0138, fixtures). `Fixture` is an abstract base, a
`Point` and an `i32`, kept as `Box<Fixture>`; its `Chest` adds `contents: List<Item>`, and
`touch`, opening it, hands the contents back as boons. A `Chest` owns memory and has a home,
so its override's result is `in self@home` (DZ0421 without it). The base's `virtual fn`
must say at least what an override says (§7.3: an override's `in` may say less, never
more), but on `Fixture` the clause is refused: `Fixture` owns no memory, so it has no home
(DZ0582). Nothing can be written that both accepts.

```dz
struct Fixture {
    pub uses: i32 = 1

    // error DZ0582: `Fixture` owns no memory, so it has no home
    pub virtual fn open(&mut self) -> List<String> in self@home kills self
}

struct Chest : Fixture {
    pub contents: List<String>

    pub override fn open(&mut self) -> List<String> in self@home kills self {
        return std::take(&mut contents)
    }
}

fn main() {
    let mut c = Chest{}
    c.contents.push(String("a sword"))
    let f: &mut Fixture = &mut c
    println!("{}", f.open().len())
}
```

**What to do.** A type with a `virtual` method may be any derived type behind a reference,
and a derived type may own memory, so `self@home` on a `virtual` (or an abstract type's)
method should be accepted whatever the base owns: through the base, the result is taken as
in the value's home, which for a base that owns nothing is wherever the value was placed. The
check is the DZ0582 in `crates/dz_check/src/ties.rs` (near line 1270); `Box<Base>`'s home is
already the box's allocation (§14.5). A pair for `tests/workspace/typed` and `typeerrors`:
the program above, and the same clause on a plain non-virtual method of a type that owns
nothing, still DZ0582.

**What the game does instead.** `Chest::touch` copies its contents out and clears them, so
the result is the caller's own (`examples/roguelike/game/src/fixture.dz`, citing this task).
