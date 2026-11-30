---
id: T-0326
title: A defer that reads a variable moved later in its scope compiles, and reads nothing
milestone: M20
status: done
kind: bug
area: ownership
---

**Done 2026-11-30**, the day the user found it. The move check walked a `defer` where it is
written, so what it read was read then, before anything after it moved. It is now walked
where it runs: at every way out of its block, the end of the block, a `return`, a `break`
or a `continue`, with what has been moved by then (spec §6.5, §10.5). A mistake in one
`defer` is one error however many ways out there are.

```dz
fn take(s: String) {
    println!("took {}", s)
}

fn main() {
    let name = String("Ada")
    defer println!("bye {}", name)
    take(name)                      // was accepted, and the defer printed "bye "
}
```

```
error[DZ0401]: `name` was moved and cannot be used again
  defer println!("bye {}", name)
                           ^^^^ a `defer` runs when its scope ends, which is after the move
  take(name)
       ---- moved here
```

Still accepted, as they should be: the variable written again before the scope ends; a way
out before the move; `return name`, whose value is made before the `defer` runs and is
still there when it does; a `defer` in an inner block that ended before the move. A block
left only by a panic runs no `defer`, so its `defer`s are not walked on that path.

No language change: §6.4 already refuses a read after a move, and §10.5 already says when a
`defer` runs.

## Where the code is

| Piece | Where |
|---|---|
| The `defer`s of each open block, and the walk at a way out (`Flow::defers`, `run_defers`) | `crates/dz_flow/src/lib.rs` |
| The ways out: `block`'s end, `ExprKind::Return`, `Break` and `Continue` (a `LoopFrame` knows how many blocks were open when it began) | `crates/dz_flow/src/lib.rs` |
| One error for one mistake (`Flow::deferred`, in `error`) | `crates/dz_flow/src/lib.rs` |
| The cases, wrong and right | `tests/flow/defer_reads_moved.dz` |

The ties check already walked a `defer` at each exit (`Exit::Defer`,
`crates/dz_flow/src/ties/body.rs`); only the move check did not.
