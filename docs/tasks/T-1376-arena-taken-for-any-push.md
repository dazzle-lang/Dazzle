---
id: T-1376
title: A trait's own `push` on a list its owner keeps an arena for leaves a value in freed memory
milestone: M22
status: open
kind: bug
area: flow
priority: high
filed: 2026-12-26
---

**Critical.** Found 2026-12-26 with T-1371. Safe code, accepted, that reads freed memory: the last line printed is a text written after it.

```dz
trait Tray {
    fn push(&mut self, s: String) -> String in self@home kills self sends s to self
    fn clear(&mut self)
}

impl Tray for List<String> {
    fn push(&mut self, s: String) -> String in self@home kills self sends s to self {
        self.insert_at(0, s)
        return self.pop() or String("none")
    }

    fn clear(&mut self) {
        println!("not cleared, {} kept", self.len())
    }
}

pub struct Lines {
    items: List<String> = List<String>()

    pub fn add(&mut self, s: String) kills self sends s to self {
        self.items.push(s)
    }

    pub fn swap(&mut self, s: String) -> String in self@home kills self sends s to self {
        return Tray::push(&mut self.items, s)
    }

    pub fn wipe(&mut self) {
        Tray::clear(&mut self.items)
    }

    pub fn reset(&mut self) kills self {
        self.items.clear()
    }

    pub fn show(&self) {
        for &s in self.items {
            println!("  {}", s)
        }
    }
}

fn main() {
    let mut l = Lines{}
    for n in 0..4 {
        l.add(format!("line number {} of a text that is long enough", n))
    }
    let out = l.swap(format!("line number {} of a text that is long enough", 99))
    l.wipe()
    for n in 0..4 {
        l.add(format!("LINE NUMBER {} OF A TEXT THAT IS LONG ENOUGH", n))
    }
    l.show()
    l.reset()
    for n in 0..4 {
        l.add(format!("AFTER RESET {} OF A TEXT THAT IS LONG ENOUGH", n))
    }
    println!("{}", out)
}
```

Prints `AFTER RESET 3 …` for `line number 3 …`. `Uses` in `crates/dz_flow/src/arenas.rs` lets a private list field have an arena when all that is done with it is a
`&self` method, `push` or `clear`, and knows the two by their names alone. A trait's own `push`, called `Tray::push(&mut self.items, s)`, may take an element out, and the list's `clear` then
frees the arena it is in. A trait's `clear` is taken for the list's as well: T-1371 stopped it resetting the arena, and here it should refuse the field one.

**The fix**: both names only where the method's owner is no trait, `res.symbol(*m).kind != SymbolKind::Trait`; any other method refuses the arena, as it does now. Not made with T-1371 because
other work was in `dz_flow` that day.

## Where the code is

| What | Where |
|---|---|
| what a field with an arena may be used for | the walk over `ExprKind::Call` in `crates/dz_flow/src/arenas.rs` |
| the reset | `ExprKind::Call` in `crates/dz_c/src/lower/exprs.rs` |
