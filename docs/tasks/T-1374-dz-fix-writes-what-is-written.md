---
id: T-1374
title: `dz fix` writes a clause that is written already, on every pass
milestone: M22
status: done
kind: bug
area: cli
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone.

```dz
struct Bus {
    pub items: List<i32>
}

struct World {
    pub bus: Bus
    pub score: i32
}

view struct Ctx {
    pub first: &i32
    pub world: &mut World
}

fn run(c: &mut Ctx) kills c.world.bus.items {
    c.world.bus.items = List<i32>()
}

fn a(w: &mut World) kills w {
    let mut c = Ctx{ first: &w.score, world: &mut w }
    run(&mut c)
}

fn main() {}
```

`DZ0415` says that `a` kills `w.score` and needs `kills w`, which is what it says. `dz fix` wrote it 32 times over and stopped with "run `dz fix` again".

**Done here: `dz fix` applies no fix that changes nothing**, whichever error offers it, so the error is shown and left to the reader.

**Open: the error itself, in `dz_flow`.** With two fields of a view struct into one owner, `first: &w.score` and `world: &mut w`, a call that kills through `c.world` is taken to
kill what `c.first` views as well: a place, `w.score`, that no clause can name, since it owns nothing. Dropping `first`, or making it a reference to something else, is accepted; the order of
the fields does not matter; `world: &mut w.bus` is refused the same. The `DZ0413` beside it, at the call's own argument, is the same mistake.

**Done with T-1452**: the check over simple instructions decides, and accepts it. Held by `tests/run/right_references`.

## Where the code is

| What | Where |
|---|---|
| the fixes applied | `fix_pass` and `changes_anything` in `crates/dz/src/main.rs`, tested there |
| `DZ0415` and its fix | `KILL_NOT_DECLARED` in `crates/dz_flow/src/ties` |
