---
id: T-0639
title: A `switch` on a value got with `or`, matched by reference, never drops it
milestone: none
status: done
kind: bug
area: backend
---

Found growing the roguelike (T-0138, 2026-12-13): the sim's hall of fame leaked every
`News` it received from its keeper's thread under `dz run --track-memory`. A `switch`
whose subject is `call() or unreachable`, its cases taking the payload by reference,
never drops the value; bound to a local first, it is dropped. Safe code that leaks is the
compiler's.

```dz
union News {
    Standing { names: List<i32> }
    Trouble {}
}

fn main() {
    let (tx, rx) = channel<News>()
    let mut names = List<i32>()
    names.push(1)
    let _ = tx.send(News::Standing{ names: names })
    switch rx.recv() or unreachable {
        case Standing(&s) {
            println!("{}", s.names.len())
        }
        case Trouble {}
    }
}
```

```
1
leak: 8 bytes allocated at src/main.dz:9
1 allocations leaked, 8 bytes
```

With `let news = rx.recv() or unreachable` and `switch news { … }` nothing leaks. The
channel only puts the list on the heap: a value that placement keeps in `main`'s region
leaks nothing anyone can see, so a `switch` on `next() or unreachable` of a function's
result looked clean in one module. The same `switch` used as a value, `let n = switch
rx.recv() or unreachable { … }`, is worth checking with it.

The sim binds the value to a local before matching it, with a comment naming this task.

**Fixed (2026-12-14).** The `switch` lowering took a subject whose C is simple for a place it
reads, and registered no drop; only a subject whose C was not simple got a temporary and its
drop at the end of the statement. `… or unreachable` lowers to the temporary the `or` filled,
a bare name. Whether the switch owns its subject is now asked of the Dazzle expression: a
local, a static, a constant, a field, a tuple part, an element or a dereference is a place,
anything else a value the switch drops. `tests/run/switch_owns_its_value` holds it, as a
statement and as a value, under `every_program_frees_everything_it_allocates` (3 allocations
leaked without the fix). The sim matches on `wait_news() or unreachable` again.

## Where the code is

| What | Where |
|---|---|
| A `switch` whose subject is not a place: `owned`, and its drop at the end of the statement | the `switch` lowering in `crates/dz_c/src/lower.rs` (`drop_temps_on_exit` and the temporaries an `or` makes) |
| What `or unreachable` yields: a value the statement owns | `or_expr` in `crates/dz_c/src/lower.rs`; what `dz_flow` records as dropped at the statement's end |
