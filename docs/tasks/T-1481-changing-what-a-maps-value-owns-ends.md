---
id: T-1481
title: Changing what a map's value owns, in a loop over the map, ends the reference to the key
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs. Refused, `DZ0413` at `k`: "`k` points into `m`":

```dz
struct Entry {
    pub name: String
    pub tags: List<i32>
}

fn main() {
    let mut m = HashMap<String, Entry>()
    m.insert(String("a"), Entry{})
    for &k, &mut e in m {
        e.tags.push(1)            // so too `e.name = String("x")`, and `e.other = null` of an `Rc`
        println!("{}", k)
    }
}
```

§6.7: a path past a map's `[*]` goes into its values, never its keys. T-1148 did this for the item itself, and T-1378 is the
same for an optional of the item; neither has the key.

**Until then:** `let name = k.clone()` before the change.

**Done 2026-12-28.** The check over simple instructions, which decides since T-1452, tells what a value owns from the map that holds the value. `tests/run/ties_over_two_containers`.

## Where the code is

| What | Where |
|---|---|
| what a `for`'s bindings point into | `crates/dz_flow/src/ties/body.rs` and `body/`; T-1148 names the functions |
| the new checker's | `crates/dz_flow/src/steps/ties*` |
