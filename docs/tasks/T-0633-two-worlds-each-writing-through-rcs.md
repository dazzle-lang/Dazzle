---
id: T-0633
title: Two worlds each writing through Rcs of their own cannot be played side by side
milestone: none
status: open
kind: design
area: language
---

**Met on 2026-12-13** in the roguelike (T-0138, "Every feature, where a game wants it"). A
war band is an `Rc<Band>` its members share, made inside a `World` and never leaving it. Its
morale and its alarm change as it fights, and the first draft wrote them through the `Rc`:
`let b = me.band or return; b.morale -= 1`. The sim's eight games, a `parallel for &mut g`
over eight worlds, each with bands of its own, were then refused (DZ0430), and its two
`parallel` blocks of two worlds each (DZ0424). The window's watched games would be too.

This is §22.4 as written, not a bug: every `Rc<Band>` made by one `Rc<Band>(…)` is taken as
one value (§14.5, D-0164), and a pass writing through one may write what another pass's
holds. Nothing in the program can say that a handle made inside a value, and kept only
there, is that value's own. The smallest program:

```dz
struct Band {
    pub morale: i32 = 3
}

struct World {
    pub members: List<Rc<Band>>

    pub World() {
        let band = Rc<Band>(Band{})
        members.push(band.clone())
        members.push(band)
    }

    pub fn lose_one(&mut self) {
        if let &mut b = members[0] {
            b.morale -= 1
        }
    }
}

fn main() {
    let mut worlds = List<World>()
    worlds.push(World())
    worlds.push(World())
    parallel for &mut w in worlds {
        w.lose_one()    // error DZ0430: every pass may write the value of an `Rc<Band>`
    }
}
```

**What the game does instead.** A band's changing state is a `Mutex<BandState>` inside the
`Band`, read with `state()` and changed with `update(fn(s) { … })` through `&Band`, so no
code writes through an `Rc<Band>` and the worlds play side by side
(`examples/roguelike/game/src/band.dz`). That is sound, and what a band shared between
threads would need anyway, but here each world's bands never leave it, so the lock only
answers the checker.

**The question for the user.** Whether the language should tell such handles apart: an `Rc`
made in a body reached through a `&mut` parameter and stored only below it, never returned,
sent out or put in a static, could be taken as that parameter's own, so two passes given two
elements write two values. It is the birthplace analysis of D-0164 given a root to belong
to. Or whether the lock is the right answer and the help of DZ0430 should name it ("keep
what they write out of `Rc`s, or behind a `Mutex`").

| Where | |
|---|---|
| The analysis that takes every `Rc<T>` of a birthplace as one value | `crates/dz_flow/src/rc_writes.rs`, D-0164, D-0165 |
| DZ0430, DZ0424 and their help | `crates/dz_flow/src/ties/report.rs` |
| The game's lock | `examples/roguelike/game/src/band.dz`, `BandState`, `Band::update` |
