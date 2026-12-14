---
id: T-0640
title: An optional made by an `if let` expression whose branch makes a `String` leaks it
milestone: none
status: open
kind: bug
area: backend
---

Found growing the roguelike (T-0138, 2026-12-14): the sim leaked a string under `dz run
--track-memory` whenever an ally struck a monster whose name is too long to be kept inside
the `String`, a goblin chieftain. The striker's name was a `String?` made by an `if let`
used as a value. Safe code that leaks is the compiler's.

```dz
struct Actor {
    pub breed: String

    pub fn name(&self) -> String {
        return format!("{}", breed)
    }
}

fn main() {
    let mut actors = List<Actor>()
    actors.push(Actor{ breed: String("goblin chieftain") })
    let striker = if let &s = actors.get(0) {
        s.name()
    } else {
        none
    }
    if let s = striker {
        println!("The {} hits.", s)
    }
}
```

```
The goblin chieftain hits.
leak: 32 bytes allocated at src/main.dz:5
1 allocations leaked, 32 bytes
```

A plain `if` made the same way, `let a = if n > 5 { none } else { name(n) }`, does not
leak, nor does it with `else if`. A name of 15 bytes or fewer is kept inside the `String`
and leaks nothing anyone sees, which is why the game ran a thousand turns of the hound
biting rats, wargs and archers before the chieftain.

The game now builds the name in a `String` assigned inside the `if let`, in `hurt`
(`examples/roguelike/game/src/combat.dz`), with a comment naming this task.

## Where the code is

| What | Where |
|---|---|
| An `if let` used as a value: the branch's result, wrapped in the optional, and where it is placed and dropped | the `if let` and `if` value lowering in `crates/dz_c/src/lower.rs` (`value_into` with a `Dest` for the optional) |
| Where the `String` the branch makes is placed: the call's `dz_result` | placement in `crates/dz_flow`; compare the plain `if`, which is placed so that it is freed |
