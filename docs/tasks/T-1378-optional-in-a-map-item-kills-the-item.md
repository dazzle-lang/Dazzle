---
id: T-1378
title: What an item's optional owns, changed in a loop over a map, ends the item
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. Refused, `DZ0413` at `e.name`. The same loop over a `List<Entity>`, and the same body on `w.map.get_mut(k)`, are accepted. T-1148 did this for what the item owns directly.

```dz
struct Health {
    pub effects: List<i32>
}

struct Entity {
    pub name: String
    pub health: Health? = none
}

struct World {
    pub map: SlotMap<Entity>
}

fn b_map_opt(w: &mut World) kills w {
    for _, &mut e in w.map {
        if let &mut h = e.health {
            while h.effects.len() > 0 {
                println!("{}", e.name)
                h.effects.remove_at(0)
            }
        }
    }
}

fn main() {
    let mut w = World{}
    b_map_opt(&mut w)
}
```

**Done with T-1452**: the check over simple instructions decides, and accepts it. Held by `tests/run/right_references`.
