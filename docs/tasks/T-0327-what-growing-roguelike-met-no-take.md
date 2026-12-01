---
id: T-0327
title: "What growing the roguelike met: no take out of &mut, list[i] != none, &T == T's help"
milestone: M20
status: open
kind: feature
area: llm-tooling
---

Met 2026-11-30 writing levels kept while the player is away
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)), as
[T-0308](T-0308-dz-fix-writes-clauses-one-call.md) collected what the first 2,000 lines met.
Each was a compile error or a second look; to be split when one is taken.

| # | What was written | What happened |
|---|---|---|
| 1 | `level.map = map` then `map = Map(1, 1)`, in a `&mut self` method, to put a level away | `DZ0402`, "cannot be moved out of a reference", though the field is written again on the next line: a field behind `&mut` is never moved out of. `std` has no `take` or `replace` to do it in one step, as Rust's `mem::take` does; D-0106 proposed `take(self.name)` and left it to the implementation. The way out was `map.clone()`, a copy of a 72 by 32 map each time a level is left. **The user's call**: a `std` function, or a rule for a move followed by a write |
| 2 | `if self.kept[i] != none`, `kept` a `List<KeptLevel?>` | `DZ0521`, "`none` needs an optional type here … nothing here expects a `T?`": the element read is a reference to the optional, and the message says nothing of that. [T-0213](T-0213-let-x-list-i-binds-reference.md)'s question met again; `for &k in self.kept { if let &_level = k { … } }` was the way out. At the least the message could say so |
| 3 | `for &key in keys`, then `key == player` | `DZ0514`, "cannot compare `&Key<Actor>` with `Key<Actor>`", with the help "cast one side": no cast does it. The help could say to bind by value, `for key in keys`, where the type is plain data |

**Why it matters.** None stops a program, but each sent a reader to the wrong fix, and an
agent meets them at the same rate. Row 1 is the only one that costs at run time.

**What it would take.** Rows 2 and 3 are a message each, in the checker. Row 1 is the
user's: a design question first.
