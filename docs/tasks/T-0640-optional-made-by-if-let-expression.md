---
id: T-0640
title: An optional made by an `if let` expression whose branch makes a `String` leaks it
milestone: none
status: done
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

**Fixed (2026-12-14).** Not the `if let` that makes the `String?`: the one that takes it,
`if let s = striker`. Its binding by value is dropped where the `if let` ends only when the
optional is the `if let`'s own, `made`, which was asked of the C: `!is_lvalue`. `striker` is
moved out, into a temporary whose C is a bare name, so the binding was taken for a view of a
place and never dropped, while `striker` had been moved from. The string is on the heap,
since `if let` takes it out of its local, so only a name past 15 bytes showed. `made` now
also asks the Dazzle expression, through `names_place`, which the `switch` of T-0639 uses
too. `tests/run/if_let_takes_its_value` holds it (2 allocations leaked without the fix), and
the game's `hurt` makes its striker's name as a `String?` again.

## Where the code is

| What | Where |
|---|---|
| An `if let` binding by value, dropped where the `if let` ends when it owns the optional: `made`, `names_place` | the `if let` and `if` value lowering in `crates/dz_c/src/lower.rs` (`value_into` with a `Dest` for the optional) |
| Where the `String` the branch makes is placed: the call's `dz_result` | placement in `crates/dz_flow`; compare the plain `if`, which is placed so that it is freed |
