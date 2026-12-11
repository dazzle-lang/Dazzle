---
id: T-0541
title: lends says what the lent threads may grow, apart from what the function grows
milestone: M19
status: done
kind: feature
area: threads
---

**Closed on 2026-12-11 with no change to the language (D-0163)**, the user's call: "close".
By then the shared region cost nothing measurable on Linux: `ecs_frames`' world lent, in the
shared region, ran 1.110 ms a frame at 11.1 MiB, and the same world in an ordinary region with
its systems recording spawns in a command buffer (T-0549) 1.122 ms at 12.0 MiB, once T-0551
had taken the huge pages out of its slots. A program that wants its world in a region uses a
command buffer, as `ecs_frames buffered` does. Reopened only if Windows shows the shared
region costing something (`tools/bench_ecs_frames.py`, T-0480); then D-0163's option D,
a property of the world's type, first. What follows is the problem as it was put.

It was marked **next, with high importance** (the user's call, 2026-12-10).

## The problem

A value a function lends to a `parallel` block goes to the shared region of the scope that
makes it (D-0161) wherever the function's `kills` clause says it may be grown (§22.12). But
`kills` says what the function grows on **any** thread, its own included. So a function that
grows the world on its own thread and lends it to threads that only write values in place
puts the whole world in the shared region, which the threads never needed.

The langbench ECS (`langbench/ecs/dazzle`) is exactly this. `physics` runs four systems in a
`parallel` block, each given its query, and none of them kills anything:

```dz
fn movement(moving: Query<&mut Velocity, &mut Position>) { … }   // no `kills`: only writes

fn physics(w: &mut World) kills w lends w {
    parallel {
        movement(w.query<&mut Velocity, &mut Position>())
        burn(w.query<&mut Burning, &mut Health>())
        …
    }
}
```

`physics` says `kills w` only to fit the systems' one stored type, `fn(w: &mut World) kills
w lends w`, which `spawner` and `fire` need for growing the world on the main thread.
`World::run` calls every system through that type, so it is `kills self lends self`, and its
caller cannot tell whose growing that is. `dz placements` on it:

```
src/main.dz:477:17: World  shared region: `main`, lent to another thread
```

The compiler already does the right thing where it can see the two apart. A list lent to a
`parallel for` that only writes its elements, measured on 2026-12-10:

| Program | `dz placements` |
|---|---|
| `fn bump(xs: &mut List<i64>) lends xs`, called from `main` | `region: main` |
| `fn bump(xs) kills xs lends xs` (it also pushes, on its own thread) | `shared region: main` |
| `main` calls `bump(&mut xs)` (lends) then `apply(&mut xs)` (kills) itself | `region: main` |
| `frame(xs) kills xs lends xs { bump(xs); apply(xs) }`, called from `main` | `shared region: main` |

The last two are the same calls; only the signature in between joins them.

## Why it matters

The shared region is correct, and much faster than the heap it replaced (T-0521), but it is
not free: every allocation takes its lock, and what it frees is kept until its scope ends
(T-0539 made that bounded, not zero). In an ordinary region there is neither. An ECS that
grows its world on the main thread and lends it to systems that only change components is
the usual shape of an ECS, and today it pays for sharing it does not do.

## Why it is the way it is

D-0119 (2026-11-25) made `lends w` one clause, "a call in a `parallel` block may change and
grow what `w` reaches", and placement read the function's `kills` for the growing. That
`kills` also counts the function's own thread was not seen until this ECS (T-0521). T-0521
put three options to the user on 2026-12-10: ties on `lends`, two clauses, or a shared region.
The user chose the shared region (D-0161), which needed no new syntax, and the other two were
not taken up ("with lent memory in a region, how much is lent matters little"). They were not
weighed and turned down.

## What could change

The block's calls already say what they grow, each by its own `kills`, which the checker
reads for the `parallel` rules (§22.8). So the function's `lends` can carry what its threads
may grow, held to the body as `lends` and `kills` are (DZ0425, DZ0426), written by `dz fix`,
carried by function types (DZ0428). Placement then puts in the shared region only what the
threads may grow; what the function grows itself stays in its caller's region. Two
spellings, from T-0521, placeholders both:

1. **Ties on `lends`**, as on `kills`: `lends w@*` for "written, never grown", `lends
   w@[Storage<Velocity>]` for what may be. `physics` would say `kills w lends w@*`.
2. **Two clauses**: `lends w` for written on another thread, in place, and something like
   `lends grows w.positions@items` for grown there. Placement reads only the second.

Either way `lends w` still keeps the caller from giving anything else that reaches `w`
(DZ0434), as now.

## Caveats, as discussed with the user

- **More to write.** Every lending function says what its threads grow apart from what it
  grows; `dz fix` writes it and the checker holds it to the body.
- **A list of functions takes the widest clause of its members.** One system whose threads
  grow the world (§22.12's own example: a `parallel for` pushing into each body's `trail`)
  makes the stored type say so, and the whole world goes back to the shared region. It
  narrows the problem; a mixed list of systems still meets it.
- **It rests on `kills` being right**, as placement already does. Frees are kills too:
  assigning over a value that owns memory kills it (§6.7), so a thread replacing a
  component's `String` must say so.
- **The shared region stays**, for threads that do grow what they are lent: two mechanisms,
  not one replacing the other.
- **It is not T-0542**: what the block's calls return each frame goes on the heap either way.
- **It changes what `lends` means**: D-0119, D-0129 and D-0161 refined, a §21 row, every
  existing clause updated by `dz fix`.
- No cost at run time: an ordinary region is cheaper than a shared one in every way.

A command buffer, the ECS's own way out, was looked at: systems that record spawns instead of
killing the world let `run` lend without killing, but only if the buffer is applied by the
world's owner (`main`), not inside `World::run`, which would be `kills self lends self` again.
And applying at the frame's end changes when bullets appear, so the ECS's checksum would no
longer match the Goose, Odin and Valk versions. The language change keeps the program as it is.

## The questions for the user

- Whether placement follows what the lent threads may grow, rather than what the function
  grows.
- Ties on `lends`, or two clauses, and the spelling.
- What a function type says when its functions differ (the narrowest clause that all fit).

## How to see it

`dz placements <dir>` (or `--format=json`) lists every allocation, where it goes and why;
hovering where a value is made in VS Code shows the same. The ECS's world and `KillFeed` show
`shared region: main, lent to another thread` today, and would show `region: main` after.

## Where the code is

| What | Where |
|---|---|
| `lends` held to the body, DZ0425 and DZ0426 | `crates/dz_check/` (the clause checks) |
| Function types carrying `lends`, DZ0428 | `crates/dz_check/`, as for `kills` (D-0129) |
| What a lent value is placed as: `lent`, `lent_seen`, `escape_of_all`, `fate_as` | `crates/dz_flow/src/placement.rs` |
| What the shared region is | `crates/dz_project/src/std/memory/shared_arena.dz`, `docs/memory.md` §11 |
| The rule as specified | spec §22.12, `docs/spec/22-threads.md`; §6.7 for what kills |
| The decisions it refines | D-0119, D-0129, D-0161 |
| The program that met it | `langbench/ecs/dazzle/src/main.dz` (`physics`, the systems' list), outside this repository |
